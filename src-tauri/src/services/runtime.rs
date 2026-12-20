use crate::process::runner::{headless_command, headless_command_with_path, run_quiet_command_with_path};
use futures_util::StreamExt;
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use tokio::sync::watch;
use uuid::Uuid;

const NODE_DIST_INDEX_URL: &str = "https://nodejs.org/dist/index.json";
const GIT_FOR_WINDOWS_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/git-for-windows/git/releases/latest";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeSource {
    System,
    Portable,
    None,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResolvedTool {
    pub source: RuntimeSource,
    pub bin_path: Option<PathBuf>,
    pub dir_path: Option<PathBuf>,
    pub version: Option<String>,
    pub major: Option<u64>,
    pub meets_requirement: bool,
}

impl ResolvedTool {
    pub fn missing() -> Self {
        Self {
            source: RuntimeSource::None,
            bin_path: None,
            dir_path: None,
            version: None,
            major: None,
            meets_requirement: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeSnapshot {
    pub node: ResolvedTool,
    pub npm: ResolvedTool,
    pub git: ResolvedTool,
    pub runtimes_dir: PathBuf,
    pub registry_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeReleaseAsset {
    pub version: String,
    pub major: u64,
    pub filename: String,
    pub download_url: String,
    pub shasums_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinGitReleaseAsset {
    pub tag: String,
    pub filename: String,
    pub download_url: String,
    pub expected_sha256: String,
}

/// Resolves where managed portable runtimes (`node/`, `git/`) are stored.
/// Portable mode keeps runtimes beside the `.exe`; standard mode uses `%LOCALAPPDATA%`
/// to avoid bloating Windows Roaming profiles (`%APPDATA%`).
pub fn resolve_runtimes_dir(settings_path: &Path, is_portable: bool) -> PathBuf {
    if is_portable {
        return settings_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("runtimes");
    }
    if let Some(local_app) = dirs::data_local_dir() {
        return local_app.join("SillyTavern-Launcher-GUI").join("runtimes");
    }
    settings_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("runtimes")
}

fn is_protected_windows_dir(dir: &Path) -> bool {
    let norm = dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    norm.contains("\\program files\\")
        || norm.ends_with("\\program files")
        || norm.contains("\\program files (x86)\\")
        || norm.ends_with("\\program files (x86)")
        || norm.contains("\\windows\\")
        || norm.ends_with("\\windows")
        || norm.contains("\\system32")
}

fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".st_write_probe_{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Chooses the smart default parent directory for a fresh SillyTavern installation:
/// `<exe_dir>` when writable and non-system (keeping portable layout), otherwise `%LOCALAPPDATA%`.
pub fn resolve_default_install_parent(exe_dir: Option<&Path>) -> (PathBuf, bool) {
    if let Some(dir) = exe_dir {
        if !is_protected_windows_dir(dir) && is_dir_writable(dir) {
            return (dir.to_path_buf(), true);
        }
    }

    let fallback = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    (fallback, false)
}

pub fn expand_windows_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let Some(end_rel) = raw[i + 1..].find('%') {
                let var_name = &raw[i + 1..i + 1 + end_rel];
                if !var_name.is_empty() {
                    if let Ok(val) = std::env::var(var_name) {
                        out.push_str(&val);
                        i += end_rel + 2;
                        continue;
                    }
                }
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn parse_reg_query_path_output(stdout: &str) -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.to_ascii_lowercase().starts_with("path") {
            continue;
        }
        // Format: `Path    REG_EXPAND_SZ    C:\...;C:\...`
        let after_type = trimmed
            .split_once("REG_EXPAND_SZ")
            .or_else(|| trimmed.split_once("REG_SZ"))
            .map(|(_, rhs)| rhs.trim());
        if let Some(raw_val) = after_type {
            let expanded = expand_windows_env_vars(raw_val);
            for segment in expanded.split(';') {
                let seg = segment.trim().trim_matches('"');
                if !seg.is_empty() {
                    dirs_out.push(PathBuf::from(seg));
                }
            }
        }
    }
    dirs_out
}

/// Reads fresh `Path` entries from Windows HKLM/HKCU Registry plus common install paths
/// so tools installed via `winget` are detected immediately without restarting the launcher.
pub async fn read_windows_registry_path() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |p: PathBuf| {
        let key = p.to_string_lossy().trim_end_matches('\\').to_ascii_lowercase();
        if !key.is_empty() && seen.insert(key) {
            paths.push(p);
        }
    };

    #[cfg(windows)]
    {
        for key in [
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            r"HKCU\Environment",
        ] {
            if let Ok((true, stdout, _)) =
                run_quiet_command_with_path("reg", &["query", key, "/v", "Path"], None, None).await
            {
                for p in parse_reg_query_path_output(&stdout) {
                    if p.is_dir() {
                        push_unique(p);
                    }
                }
            }
        }

        if let Ok(pf) = std::env::var("ProgramFiles") {
            let pf_path = PathBuf::from(pf);
            for rel in ["nodejs", "Git\\cmd", "Git\\mingw64\\bin"] {
                let cand = pf_path.join(rel);
                if cand.is_dir() {
                    push_unique(cand);
                }
            }
        }
        if let Some(local_app) = dirs::data_local_dir() {
            for rel in ["Programs\\nodejs", "Programs\\Git\\cmd"] {
                let cand = local_app.join(rel);
                if cand.is_dir() {
                    push_unique(cand);
                }
            }
        }
    }

    paths
}

fn find_system_binary(names: &[&str], extra_dirs: &[PathBuf], exclude_root: &Path) -> Option<PathBuf> {
    let exclude_norm = exclude_root
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }
    search_dirs.extend(extra_dirs.iter().cloned());

    let mut seen = HashSet::new();
    for dir in search_dirs {
        let dir_norm = dir
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if dir_norm.is_empty() || !seen.insert(dir_norm.clone()) {
            continue;
        }
        if !exclude_norm.is_empty() && dir_norm.starts_with(&exclude_norm) {
            continue;
        }
        for name in names {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn parse_node_version_string(raw: &str) -> (String, u64) {
    let trimmed = raw.trim().to_string();
    let clean = trimmed.trim_start_matches('v');
    let major = clean
        .split('.')
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    (trimmed, major)
}

async fn probe_node_binary(bin: &Path, required_major: u64, source: RuntimeSource) -> Option<ResolvedTool> {
    if !bin.is_file() {
        return None;
    }
    let bin_str = bin.to_string_lossy().to_string();
    let (ok, out, _) = run_quiet_command_with_path(&bin_str, &["--version"], None, None)
        .await
        .ok()?;
    if !ok || out.is_empty() {
        return None;
    }
    let (version, major) = parse_node_version_string(&out);
    if major == 0 {
        return None;
    }
    Some(ResolvedTool {
        source,
        dir_path: bin.parent().map(Path::to_path_buf),
        bin_path: Some(bin.to_path_buf()),
        version: Some(version),
        major: Some(major),
        meets_requirement: major >= required_major,
    })
}

async fn probe_npm_for_node(node: &ResolvedTool, extra_dirs: &[PathBuf], runtimes_dir: &Path) -> ResolvedTool {
    let npm_name = if cfg!(windows) { "npm.cmd" } else { "npm" };

    // Prefer npm sitting right beside the selected node binary
    if let Some(dir) = node.dir_path.as_deref() {
        let sibling = dir.join(npm_name);
        if sibling.is_file() {
            let path_env = build_single_dir_prepended_path(dir, extra_dirs);
            let bin_str = sibling.to_string_lossy().to_string();
            if let Ok((true, out, _)) =
                run_quiet_command_with_path(&bin_str, &["--version"], None, path_env.as_deref()).await
            {
                if !out.is_empty() {
                    return ResolvedTool {
                        source: node.source,
                        bin_path: Some(sibling),
                        dir_path: Some(dir.to_path_buf()),
                        version: Some(out),
                        major: None,
                        meets_requirement: true,
                    };
                }
            }
        }
    }

    // Fallback to system PATH npm
    let names: &[&str] = if cfg!(windows) {
        &["npm.cmd", "npm"]
    } else {
        &["npm"]
    };
    if let Some(bin) = find_system_binary(names, extra_dirs, runtimes_dir) {
        let bin_str = bin.to_string_lossy().to_string();
        if let Ok((true, out, _)) =
            run_quiet_command_with_path(&bin_str, &["--version"], None, None).await
        {
            if !out.is_empty() {
                return ResolvedTool {
                    source: RuntimeSource::System,
                    dir_path: bin.parent().map(Path::to_path_buf),
                    bin_path: Some(bin),
                    version: Some(out),
                    major: None,
                    meets_requirement: true,
                };
            }
        }
    }

    ResolvedTool::missing()
}

async fn probe_git_binary(bin: &Path, source: RuntimeSource) -> Option<ResolvedTool> {
    if !bin.is_file() {
        return None;
    }
    let bin_str = bin.to_string_lossy().to_string();
    let (ok, out, _) = run_quiet_command_with_path(&bin_str, &["--version"], None, None)
        .await
        .ok()?;
    if !ok || out.is_empty() {
        return None;
    }
    Some(ResolvedTool {
        source,
        dir_path: bin.parent().map(Path::to_path_buf),
        bin_path: Some(bin.to_path_buf()),
        version: Some(out),
        major: None,
        meets_requirement: true,
    })
}

pub fn portable_node_dir(runtimes_dir: &Path) -> PathBuf {
    runtimes_dir.join("node")
}

pub fn portable_node_bin(runtimes_dir: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "node.exe" } else { "node" };
    portable_node_dir(runtimes_dir).join(exe)
}

pub fn portable_git_dir(runtimes_dir: &Path) -> PathBuf {
    runtimes_dir.join("git")
}

pub fn portable_git_bin(runtimes_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        let cmd_bin = portable_git_dir(runtimes_dir).join("cmd").join("git.exe");
        if cmd_bin.is_file() {
            return cmd_bin;
        }
        let mingw_bin = portable_git_dir(runtimes_dir)
            .join("mingw64")
            .join("bin")
            .join("git.exe");
        if mingw_bin.is_file() {
            return mingw_bin;
        }
        cmd_bin
    } else {
        portable_git_dir(runtimes_dir).join("bin").join("git")
    }
}

pub fn has_portable_runtime(runtimes_dir: &Path, tool: &str) -> bool {
    match tool {
        "node" => portable_node_bin(runtimes_dir).is_file(),
        "git" => portable_git_bin(runtimes_dir).is_file(),
        _ => false,
    }
}

/// Detects active Node.js, npm, and Git runtimes.
/// Priority: valid system runtime (meeting `required_node_major`) -> valid managed portable runtime -> outdated system runtime (for diagnostics).
pub async fn resolve_runtime_snapshot(
    runtimes_dir: &Path,
    required_node_major: u64,
) -> RuntimeSnapshot {
    let registry_paths = read_windows_registry_path().await;

    let node_names: &[&str] = if cfg!(windows) {
        &["node.exe"]
    } else {
        &["node"]
    };
    let system_node = match find_system_binary(node_names, &registry_paths, runtimes_dir) {
        Some(bin) => probe_node_binary(&bin, required_node_major, RuntimeSource::System).await,
        None => None,
    };

    let portable_node = probe_node_binary(
        &portable_node_bin(runtimes_dir),
        required_node_major,
        RuntimeSource::Portable,
    )
    .await;

    let node = match (&system_node, &portable_node) {
        (Some(sys), _) if sys.meets_requirement => sys.clone(),
        (_, Some(port)) if port.meets_requirement => port.clone(),
        (Some(sys), _) => sys.clone(),
        (_, Some(port)) => port.clone(),
        (None, None) => ResolvedTool::missing(),
    };

    let npm = probe_npm_for_node(&node, &registry_paths, runtimes_dir).await;

    let git_names: &[&str] = if cfg!(windows) {
        &["git.exe"]
    } else {
        &["git"]
    };
    let system_git = match find_system_binary(git_names, &registry_paths, runtimes_dir) {
        Some(bin) => probe_git_binary(&bin, RuntimeSource::System).await,
        None => None,
    };
    let portable_git =
        probe_git_binary(&portable_git_bin(runtimes_dir), RuntimeSource::Portable).await;

    let git = match (system_git, portable_git) {
        (Some(sys), _) => sys,
        (None, Some(port)) => port,
        (None, None) => ResolvedTool::missing(),
    };

    RuntimeSnapshot {
        node,
        npm,
        git,
        runtimes_dir: runtimes_dir.to_path_buf(),
        registry_paths,
    }
}

fn build_single_dir_prepended_path(prepend_dir: &Path, extra_dirs: &[PathBuf]) -> Option<OsString> {
    let mut dirs_vec: Vec<PathBuf> = vec![prepend_dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        dirs_vec.extend(std::env::split_paths(&existing));
    }
    dirs_vec.extend(extra_dirs.iter().cloned());
    dedup_and_join_paths(dirs_vec)
}

fn dedup_and_join_paths(paths: Vec<PathBuf>) -> Option<OsString> {
    let mut unique: Vec<PathBuf> = Vec::with_capacity(paths.len());
    let mut seen: HashSet<String> = HashSet::new();
    for p in paths {
        let key = p
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if !key.is_empty() && seen.insert(key) {
            unique.push(p);
        }
    }
    std::env::join_paths(unique).ok()
}

/// Builds the effective `PATH` for child subprocesses:
/// - Prepends managed portable `node` and/or `git/cmd` when selected (preventing outdated system tools from shadowing them).
/// - Appends freshly queried Registry `PATH` entries so `winget`-installed tools work immediately without app restart.
pub fn build_effective_path(
    snapshot: &RuntimeSnapshot,
    base_path: Option<&OsStr>,
) -> Option<OsString> {
    let mut entries: Vec<PathBuf> = Vec::new();

    if snapshot.node.source == RuntimeSource::Portable {
        if let Some(dir) = &snapshot.node.dir_path {
            entries.push(dir.clone());
        }
    }
    if snapshot.git.source == RuntimeSource::Portable {
        if let Some(dir) = &snapshot.git.dir_path {
            entries.push(dir.clone());
        }
        let mingw_bin = portable_git_dir(&snapshot.runtimes_dir)
            .join("mingw64")
            .join("bin");
        if mingw_bin.is_dir() {
            entries.push(mingw_bin);
        }
    }

    if let Some(raw_base) = base_path {
        entries.extend(std::env::split_paths(raw_base));
    }
    entries.extend(snapshot.registry_paths.iter().cloned());

    if entries.is_empty() {
        return None;
    }
    dedup_and_join_paths(entries)
}

/// Selects the newest official Node.js LTS release supporting the target Windows ZIP archive.
pub fn parse_nodejs_lts_index(
    raw_json: &str,
    arch_file_key: &str,
    arch_suffix: &str,
    min_major: u64,
) -> Result<NodeReleaseAsset, String> {
    let list: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid JSON from nodejs.org dist index: {e}"))?;
    let arr = list
        .as_array()
        .ok_or_else(|| "Unexpected format from nodejs.org dist index.".to_string())?;

    for item in arr {
        let is_lts = item
            .get("lts")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        if !is_lts {
            continue;
        }
        let Some(version) = item.get("version").and_then(|v| v.as_str()) else {
            continue;
        };
        let (_, major) = parse_node_version_string(version);
        if major < min_major {
            continue;
        }
        let has_zip = item
            .get("files")
            .and_then(|v| v.as_array())
            .is_some_and(|files| files.iter().any(|f| f.as_str() == Some(arch_file_key)));
        if !has_zip {
            continue;
        }

        let filename = format!("node-{version}-{arch_suffix}.zip");
        return Ok(NodeReleaseAsset {
            version: version.to_string(),
            major,
            download_url: format!("https://nodejs.org/dist/{version}/{filename}"),
            shasums_url: format!("https://nodejs.org/dist/{version}/SHASUMS256.txt"),
            filename,
        });
    }

    Err(format!(
        "No official Node.js LTS >= {min_major} release with `{arch_file_key}` was found."
    ))
}

/// Parses a `SHASUMS256.txt` document and returns the expected 64-char hex SHA-256 for `filename`.
pub fn parse_shasums256(content: &str, filename: &str) -> Result<String, String> {
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let clean_name = name.trim_start_matches('*');
        if clean_name == filename && is_valid_sha256_hex(hash) {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(format!(
        "SHA-256 checksum for `{filename}` was not found in SHASUMS256.txt."
    ))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses GitHub's latest `git-for-windows/git` release payload for the 64-bit MinGit ZIP and its SHA-256.
pub fn parse_mingit_release(raw_json: &str) -> Result<MinGitReleaseAsset, String> {
    static ASSET_RE: OnceLock<Regex> = OnceLock::new();
    let asset_re = ASSET_RE.get_or_init(|| {
        Regex::new(r"^MinGit-[0-9][A-Za-z0-9._-]*-64-bit\.zip$").expect("valid MinGit regex")
    });

    let root: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid JSON from Git for Windows release API: {e}"))?;
    let tag = root
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("latest")
        .to_string();
    let body = root.get("body").and_then(|v| v.as_str()).unwrap_or("");
    let assets = root
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Git for Windows release response contains no assets.".to_string())?;

    for asset in assets {
        let Some(name) = asset.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.contains("busybox") || !asset_re.is_match(name) {
            continue;
        }
        let Some(url) = asset.get("browser_download_url").and_then(|v| v.as_str()) else {
            continue;
        };

        // 1. Prefer GitHub's structured asset `digest` (`sha256:<hex>`)
        let digest_sha = asset
            .get("digest")
            .and_then(|v| v.as_str())
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|h| is_valid_sha256_hex(h))
            .map(str::to_ascii_lowercase);

        // 2. Fallback to parsing the markdown checksum table in the release body
        let body_sha = digest_sha.or_else(|| parse_mingit_body_sha256(body, name));

        let expected_sha256 = body_sha.ok_or_else(|| {
            format!("Refusing to download `{name}`: SHA-256 digest missing from GitHub release metadata.")
        })?;

        return Ok(MinGitReleaseAsset {
            tag,
            filename: name.to_string(),
            download_url: url.to_string(),
            expected_sha256,
        });
    }

    Err("Could not find a 64-bit MinGit ZIP asset in the latest Git for Windows release.".to_string())
}

fn parse_mingit_body_sha256(body: &str, filename: &str) -> Option<String> {
    for line in body.lines() {
        if !line.contains(filename) {
            continue;
        }
        for token in line.split(|c: char| c.is_whitespace() || c == '|' || c == '`') {
            if is_valid_sha256_hex(token) {
                return Some(token.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Streams a URL to `dest_part` while computing SHA-256 and checking cancellation between chunks.
pub async fn download_file_verified<F>(
    client: &reqwest::Client,
    url: &str,
    dest_part: &Path,
    expected_sha256: Option<&str>,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    mut on_progress: F,
) -> Result<String, String>
where
    F: FnMut(DownloadProgress),
{
    if let Some(parent) = dest_part.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating download directory: {e}"))?;
    }

    let resp = client
        .get(url)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .send()
        .await
        .map_err(|e| format!("Download request failed for {url}: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Download failed for {url}: HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length();
    let mut file = fs::File::create(dest_part)
        .map_err(|e| format!("Failed creating temporary download file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_reported_pct: Option<u8> = None;
    let mut last_reported_bytes: u64 = 0;
    let mut stream = resp.bytes_stream();
    let cancel_opt = cancel_rx;

    while let Some(chunk_res) = stream.next().await {
        if let Some(rx) = cancel_opt.as_deref() {
            if *rx.borrow() {
                drop(file);
                let _ = fs::remove_file(dest_part);
                return Err("SETUP_CANCELLED".to_string());
            }
        }

        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(dest_part);
                return Err(format!("Download stream interrupted: {e}"));
            }
        };

        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(dest_part);
            return Err(format!("Failed writing downloaded bytes: {e}"));
        }
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;

        let pct = total_bytes
            .and_then(|tot| (downloaded.saturating_mul(100)).checked_div(tot))
            .map(|p| p.min(100) as u8);

        let should_emit = match (pct, last_reported_pct) {
            (Some(p), Some(prev)) => p >= prev.saturating_add(2) || p == 100,
            (Some(_), None) => true,
            (None, _) => downloaded.saturating_sub(last_reported_bytes) >= 512 * 1024,
        };
        if should_emit {
            last_reported_pct = pct;
            last_reported_bytes = downloaded;
            on_progress(DownloadProgress {
                downloaded_bytes: downloaded,
                total_bytes,
                percent: pct,
            });
        }
    }

    file.flush()
        .map_err(|e| format!("Failed flushing downloaded file: {e}"))?;
    drop(file);

    let actual_sha256 = format!("{:x}", hasher.finalize());
    if let Some(expected) = expected_sha256 {
        if !actual_sha256.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(dest_part);
            return Err(format!(
                "SHA-256 verification failed (expected {expected}, got {actual_sha256}). Download discarded."
            ));
        }
    }

    Ok(actual_sha256)
}

/// Safely extracts a ZIP archive into `dest_dir` with strict Zip Slip protection (`enclosed_name()`).
/// When `strip_single_root` is true and every entry shares one top-level directory, that prefix is stripped.
pub fn extract_zip_safe(
    zip_path: &Path,
    dest_dir: &Path,
    strip_single_root: bool,
) -> Result<(), String> {
    let file =
        fs::File::open(zip_path).map_err(|e| format!("Failed opening archive {}: {e}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    // Check if every entry shares a single top-level root component
    let shared_root: Option<OsString> = if strip_single_root && !archive.is_empty() {
        let mut common: Option<OsString> = None;
        let mut all_match = true;
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("Failed reading ZIP entry #{i}: {e}"))?;
            let Some(enclosed) = entry.enclosed_name() else {
                return Err("Archive contains an unsafe path traversal entry (Zip Slip blocked).".to_string());
            };
            let first = enclosed.components().next().and_then(|c| match c {
                Component::Normal(s) => Some(s.to_os_string()),
                _ => None,
            });
            match (&common, first) {
                (None, Some(root)) => common = Some(root),
                (Some(prev), Some(curr)) if *prev == curr => {}
                _ => {
                    all_match = false;
                    break;
                }
            }
        }
        if all_match {
            common
        } else {
            None
        }
    } else {
        None
    };

    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating extraction directory: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading ZIP entry #{i}: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err("Archive contains an unsafe path traversal entry (Zip Slip blocked).".to_string());
        };

        let rel_path: PathBuf = if let Some(ref root) = shared_root {
            let stripped = enclosed.strip_prefix(root).unwrap_or(&enclosed);
            if stripped.as_os_str().is_empty() {
                continue;
            }
            stripped.to_path_buf()
        } else {
            enclosed
        };

        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed creating extracted folder {}: {e}", out_path.display()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating parent folder {}: {e}", parent.display()))?;
            }
            let mut out_file = fs::File::create(&out_path)
                .map_err(|e| format!("Failed creating extracted file {}: {e}", out_path.display()))?;
            std::io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Failed extracting file {}: {e}", out_path.display()))?;
        }
    }

    Ok(())
}

fn swap_staged_dir(staging_dir: &Path, final_dir: &Path) -> Result<(), String> {
    let backup_old = final_dir.with_file_name(format!(
        "{}.old-{}",
        final_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("runtime"),
        Uuid::new_v4()
    ));

    let had_existing = final_dir.exists();
    if had_existing {
        fs::rename(final_dir, &backup_old)
            .map_err(|e| format!("Could not replace existing runtime folder {}: {e}", final_dir.display()))?;
    }

    if let Err(e) = fs::rename(staging_dir, final_dir) {
        if had_existing {
            let _ = fs::rename(&backup_old, final_dir);
        }
        return Err(format!("Could not finalize runtime folder {}: {e}", final_dir.display()));
    }

    if had_existing {
        let _ = fs::remove_dir_all(&backup_old);
    }
    Ok(())
}

/// Downloads, verifies (SHA-256), and extracts official portable Node.js LTS into `<runtimes_dir>/node`.
pub async fn install_portable_node<F>(
    runtimes_dir: &Path,
    min_major: u64,
    mut cancel_rx: Option<&mut watch::Receiver<bool>>,
    mut on_status: F,
) -> Result<ResolvedTool, String>
where
    F: FnMut(&str, Option<u8>),
{
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    on_status("Querying official Node.js LTS release metadata...", Some(5));
    let index_resp = client
        .get(NODE_DIST_INDEX_URL)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .send()
        .await
        .map_err(|e| format!("Failed fetching Node.js release index: {e}"))?;
    if !index_resp.status().is_success() {
        return Err(format!("nodejs.org returned HTTP {}", index_resp.status()));
    }
    let index_text = index_resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Node.js index body: {e}"))?;

    let (file_key, suffix) = if cfg!(target_arch = "aarch64") {
        ("win-arm64-zip", "win-arm64")
    } else {
        ("win-x64-zip", "win-x64")
    };
    let asset = parse_nodejs_lts_index(&index_text, file_key, suffix, min_major)?;

    on_status(
        &format!("Fetching SHA-256 checksum for Node.js {}...", asset.version),
        Some(10),
    );
    let sha_resp = client
        .get(&asset.shasums_url)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .send()
        .await
        .map_err(|e| format!("Failed fetching Node.js SHASUMS256.txt: {e}"))?;
    if !sha_resp.status().is_success() {
        return Err(format!("Failed fetching SHASUMS256.txt: HTTP {}", sha_resp.status()));
    }
    let sha_text = sha_resp
        .text()
        .await
        .map_err(|e| format!("Failed reading SHASUMS256.txt: {e}"))?;
    let expected_sha = parse_shasums256(&sha_text, &asset.filename)?;

    let part_path = runtimes_dir
        .join(".downloads")
        .join(format!("{}.part", asset.filename));

    on_status(
        &format!("Downloading Node.js {} ({})...", asset.version, asset.filename),
        Some(12),
    );
    let ver_label = asset.version.clone();
    download_file_verified(
        &client,
        &asset.download_url,
        &part_path,
        Some(&expected_sha),
        cancel_rx.as_deref_mut(),
        |prog| {
            let dl_mb = prog.downloaded_bytes as f64 / (1024.0 * 1024.0);
            let msg = match prog.total_bytes {
                Some(tot) => {
                    let tot_mb = tot as f64 / (1024.0 * 1024.0);
                    format!("Downloading Node.js {ver_label} ({dl_mb:.1} / {tot_mb:.1} MB)...")
                }
                None => format!("Downloading Node.js {ver_label} ({dl_mb:.1} MB)..."),
            };
            let scaled = prog.percent.map(|p| 12 + ((p as u16 * 63) / 100) as u8);
            on_status(&msg, scaled);
        },
    )
    .await?;

    if let Some(rx) = cancel_rx.as_deref() {
        if *rx.borrow() {
            let _ = fs::remove_file(&part_path);
            return Err("SETUP_CANCELLED".to_string());
        }
    }

    on_status(
        &format!("SHA-256 verified. Extracting Node.js {}...", asset.version),
        Some(80),
    );
    let staging_dir = runtimes_dir
        .join(".staging")
        .join(format!("node-{}", Uuid::new_v4()));
    let zip_clone = part_path.clone();
    let stage_clone = staging_dir.clone();
    let extract_res =
        tokio::task::spawn_blocking(move || extract_zip_safe(&zip_clone, &stage_clone, true))
            .await
            .map_err(|e| format!("Extraction task panicked: {e}"))?;
    let _ = fs::remove_file(&part_path);
    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    on_status("Verifying extracted portable Node.js binary...", Some(92));
    let staged_node_exe = staging_dir.join(if cfg!(windows) { "node.exe" } else { "node" });
    let verify = probe_node_binary(&staged_node_exe, min_major, RuntimeSource::Portable).await;
    if !verify.as_ref().is_some_and(|v| v.meets_requirement) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err("Extracted portable Node.js binary failed verification.".to_string());
    }

    let final_dir = portable_node_dir(runtimes_dir);
    let stage_for_swap = staging_dir.clone();
    let final_for_swap = final_dir.clone();
    tokio::task::spawn_blocking(move || swap_staged_dir(&stage_for_swap, &final_for_swap))
        .await
        .map_err(|e| format!("Runtime swap task failed: {e}"))??;

    let resolved = probe_node_binary(
        &portable_node_bin(runtimes_dir),
        min_major,
        RuntimeSource::Portable,
    )
    .await
    .ok_or_else(|| "Portable Node.js binary not accessible after install.".to_string())?;

    on_status(
        &format!(
            "Portable Node.js {} ready.",
            resolved.version.as_deref().unwrap_or(&asset.version)
        ),
        Some(100),
    );
    Ok(resolved)
}

/// Downloads, verifies (SHA-256), and extracts official portable MinGit into `<runtimes_dir>/git`.
pub async fn install_portable_git<F>(
    runtimes_dir: &Path,
    mut cancel_rx: Option<&mut watch::Receiver<bool>>,
    mut on_status: F,
) -> Result<ResolvedTool, String>
where
    F: FnMut(&str, Option<u8>),
{
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Failed creating HTTP client: {e}"))?;

    on_status("Querying official Git for Windows (MinGit) release...", Some(5));
    let rel_resp = client
        .get(GIT_FOR_WINDOWS_LATEST_RELEASE_URL)
        .header("User-Agent", "SillyTavern-Launcher-GUI")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Failed querying Git for Windows release API: {e}"))?;
    if !rel_resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", rel_resp.status()));
    }
    let rel_text = rel_resp
        .text()
        .await
        .map_err(|e| format!("Failed reading Git for Windows release body: {e}"))?;
    let asset = parse_mingit_release(&rel_text)?;

    let part_path = runtimes_dir
        .join(".downloads")
        .join(format!("{}.part", asset.filename));

    on_status(&format!("Downloading {}...", asset.filename), Some(10));
    let name_label = asset.filename.clone();
    download_file_verified(
        &client,
        &asset.download_url,
        &part_path,
        Some(&asset.expected_sha256),
        cancel_rx.as_deref_mut(),
        |prog| {
            let dl_mb = prog.downloaded_bytes as f64 / (1024.0 * 1024.0);
            let msg = match prog.total_bytes {
                Some(tot) => {
                    let tot_mb = tot as f64 / (1024.0 * 1024.0);
                    format!("Downloading {name_label} ({dl_mb:.1} / {tot_mb:.1} MB)...")
                }
                None => format!("Downloading {name_label} ({dl_mb:.1} MB)..."),
            };
            let scaled = prog.percent.map(|p| 10 + ((p as u16 * 65) / 100) as u8);
            on_status(&msg, scaled);
        },
    )
    .await?;

    if let Some(rx) = cancel_rx.as_deref() {
        if *rx.borrow() {
            let _ = fs::remove_file(&part_path);
            return Err("SETUP_CANCELLED".to_string());
        }
    }

    on_status(&format!("SHA-256 verified. Extracting {}...", asset.filename), Some(80));
    let staging_dir = runtimes_dir
        .join(".staging")
        .join(format!("git-{}", Uuid::new_v4()));
    let zip_clone = part_path.clone();
    let stage_clone = staging_dir.clone();
    let extract_res =
        tokio::task::spawn_blocking(move || extract_zip_safe(&zip_clone, &stage_clone, false))
            .await
            .map_err(|e| format!("Extraction task panicked: {e}"))?;
    let _ = fs::remove_file(&part_path);
    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    on_status("Verifying extracted portable Git binary...", Some(92));
    let staged_git_exe = staging_dir.join("cmd").join("git.exe");
    let verify = probe_git_binary(&staged_git_exe, RuntimeSource::Portable).await;
    if verify.is_none() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err("Extracted portable MinGit binary failed verification.".to_string());
    }

    let final_dir = portable_git_dir(runtimes_dir);
    let stage_for_swap = staging_dir.clone();
    let final_for_swap = final_dir.clone();
    tokio::task::spawn_blocking(move || swap_staged_dir(&stage_for_swap, &final_for_swap))
        .await
        .map_err(|e| format!("Runtime swap task failed: {e}"))??;

    let resolved = probe_git_binary(&portable_git_bin(runtimes_dir), RuntimeSource::Portable)
        .await
        .ok_or_else(|| "Portable Git binary not accessible after install.".to_string())?;

    on_status(
        &format!(
            "Portable Git ready ({}).",
            resolved.version.as_deref().unwrap_or(&asset.tag)
        ),
        Some(100),
    );
    Ok(resolved)
}

/// Removes a managed portable runtime directory (`node` or `git`) safely.
pub async fn remove_portable_runtime(runtimes_dir: &Path, tool: &str) -> Result<(), String> {
    let target = match tool {
        "node" => portable_node_dir(runtimes_dir),
        "git" => portable_git_dir(runtimes_dir),
        _ => return Err(format!("Unsupported portable runtime tool: {tool}")),
    };
    if !target.exists() {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || fs::remove_dir_all(&target))
        .await
        .map_err(|e| format!("Failed joining removal task: {e}"))?
        .map_err(|e| format!("Failed removing portable {tool} runtime: {e}"))
}

/// Helper to spawn a binary with an optional explicit `PATH` (used by runtime verification helpers).
#[allow(dead_code)]
pub fn create_runtime_command(program: &str, path_env: Option<&OsStr>) -> tokio::process::Command {
    match path_env {
        Some(p) => headless_command_with_path(program, Some(p)),
        None => headless_command(program),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_nodejs_lts_index_and_shasums256() {
        let index = r#"[
            {"version":"v27.1.0","lts":false,"files":["win-x64-zip"]},
            {"version":"v24.5.0","lts":"Krypton","files":["linux-x64"]},
            {"version":"v22.14.0","lts":"Jod","files":["win-x64-zip","win-arm64-zip"]},
            {"version":"v18.20.0","lts":"Hydrogen","files":["win-x64-zip"]}
        ]"#;
        let asset = parse_nodejs_lts_index(index, "win-x64-zip", "win-x64", 20).unwrap();
        assert_eq!(asset.version, "v22.14.0");
        assert_eq!(asset.major, 22);
        assert_eq!(asset.filename, "node-v22.14.0-win-x64.zip");
        assert_eq!(
            asset.download_url,
            "https://nodejs.org/dist/v22.14.0/node-v22.14.0-win-x64.zip"
        );

        let shasums = "\
0000000000000000000000000000000000000000000000000000000000000000  node-v22.14.0-linux-x64.tar.xz
a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90  node-v22.14.0-win-x64.zip
";
        let sha = parse_shasums256(shasums, "node-v22.14.0-win-x64.zip").unwrap();
        assert_eq!(
            sha,
            "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90"
        );
        assert!(parse_shasums256(shasums, "missing.zip").is_err());
    }

    #[test]
    fn parses_mingit_release_digest_and_body_fallback() {
        let with_digest = r#"{
            "tag_name": "v2.56.1.windows.2",
            "body": "",
            "assets": [
                {
                    "name": "MinGit-2.56.1.2-busybox-64-bit.zip",
                    "browser_download_url": "https://example.invalid/busybox.zip",
                    "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"
                },
                {
                    "name": "MinGit-2.56.1.2-64-bit.zip",
                    "browser_download_url": "https://example.invalid/mingit.zip",
                    "digest": "sha256:e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28"
                }
            ]
        }"#;
        let parsed = parse_mingit_release(with_digest).unwrap();
        assert_eq!(parsed.filename, "MinGit-2.56.1.2-64-bit.zip");
        assert_eq!(
            parsed.expected_sha256,
            "e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28"
        );

        let body_only = r#"{
            "tag_name": "v2.55.0.windows.1",
            "body": "| Filename | SHA-256 |\n|---|---|\n| MinGit-2.55.0-64-bit.zip | abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789 |\n",
            "assets": [
                {
                    "name": "MinGit-2.55.0-64-bit.zip",
                    "browser_download_url": "https://example.invalid/mingit-2.55.zip"
                }
            ]
        }"#;
        let parsed2 = parse_mingit_release(body_only).unwrap();
        assert_eq!(
            parsed2.expected_sha256,
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        );
    }

    #[test]
    fn extracts_zip_safely_and_rejects_zip_slip() {
        let tmp = TempDir::new().unwrap();

        // 1. Valid ZIP with single top-level root folder stripped
        let good_zip = tmp.path().join("node.zip");
        {
            let f = fs::File::create(&good_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("node-v22-win-x64/node.exe", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"fake-node").unwrap();
            zw.start_file("node-v22-win-x64/sub/npm.cmd", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"@echo npm").unwrap();
            zw.finish().unwrap();
        }
        let dest = tmp.path().join("extracted");
        extract_zip_safe(&good_zip, &dest, true).unwrap();
        assert_eq!(fs::read(dest.join("node.exe")).unwrap(), b"fake-node");
        assert_eq!(fs::read(dest.join("sub").join("npm.cmd")).unwrap(), b"@echo npm");

        // 2. Malicious ZIP attempting Zip Slip traversal
        let bad_zip = tmp.path().join("evil.zip");
        {
            let f = fs::File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            zw.start_file("../escape.txt", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"pwned").unwrap();
            zw.finish().unwrap();
        }
        let dest2 = tmp.path().join("extracted2");
        assert!(extract_zip_safe(&bad_zip, &dest2, false).is_err());
        assert!(!tmp.path().join("escape.txt").exists());
    }

    #[test]
    fn builds_effective_path_prepending_portable_runtimes() {
        let tmp = TempDir::new().unwrap();
        let node_dir = tmp.path().join("runtimes").join("node");
        let git_cmd = tmp.path().join("runtimes").join("git").join("cmd");
        fs::create_dir_all(&node_dir).unwrap();
        fs::create_dir_all(&git_cmd).unwrap();

        let snap = RuntimeSnapshot {
            node: ResolvedTool {
                source: RuntimeSource::Portable,
                bin_path: Some(node_dir.join("node.exe")),
                dir_path: Some(node_dir.clone()),
                version: Some("v22.14.0".to_string()),
                major: Some(22),
                meets_requirement: true,
            },
            npm: ResolvedTool::missing(),
            git: ResolvedTool {
                source: RuntimeSource::Portable,
                bin_path: Some(git_cmd.join("git.exe")),
                dir_path: Some(git_cmd.clone()),
                version: Some("git version 2.56.1".to_string()),
                major: None,
                meets_requirement: true,
            },
            runtimes_dir: tmp.path().join("runtimes"),
            registry_paths: vec![PathBuf::from(r"C:\ExtraRegTool")],
        };

        let base = std::env::join_paths([PathBuf::from(r"C:\Windows\System32")]).unwrap();
        let effective = build_effective_path(&snap, Some(&base)).unwrap();
        let parts: Vec<PathBuf> = std::env::split_paths(&effective).collect();
        assert_eq!(parts[0], node_dir);
        assert_eq!(parts[1], git_cmd);
        assert!(parts.contains(&PathBuf::from(r"C:\Windows\System32")));
        assert!(parts.contains(&PathBuf::from(r"C:\ExtraRegTool")));
    }
}
