use crate::process::runner::run_streaming_command;
use crate::services::sillytavern::stop_server;
use crate::state::{AppState, ServerStatus};
use chrono::{DateTime, Local};
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, Clone, Serialize)]
pub struct BackupEntry {
    pub filename: String,
    pub format: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub path: String,
}

fn is_safe_single_segment(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains(':')
}

fn sanitize_filename_part(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

pub fn list_user_accounts(st_dir: &Path) -> Vec<String> {
    let data_dir = st_dir.join("data");
    if !data_dir.is_dir() {
        return Vec::new();
    }
    let mut accounts = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    if !name.starts_with('_') && !name.starts_with('.') {
                        accounts.push(name.to_string());
                    }
                }
            }
        }
    }
    accounts.sort();
    accounts
}

pub fn list_backups(backup_dir: &Path) -> Vec<BackupEntry> {
    if !backup_dir.is_dir() {
        return Vec::new();
    }

    let mut entries: Vec<(std::time::SystemTime, BackupEntry)> = Vec::new();
    if let Ok(rd) = fs::read_dir(backup_dir) {
        for item in rd.flatten() {
            let path = item.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase());
            let Some(format) = ext.filter(|e| e == "zip" || e == "7z") else {
                continue;
            };
            let Some(filename) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Ok(meta) = item.metadata() else {
                continue;
            };
            let modified = meta
                .modified()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            let created_dt: DateTime<Local> = modified.into();

            entries.push((
                modified,
                BackupEntry {
                    filename: filename.to_string(),
                    format,
                    size_bytes: meta.len(),
                    created_at: created_dt.format("%Y-%m-%d %H:%M").to_string(),
                    path: path.to_string_lossy().to_string(),
                },
            ));
        }
    }

    entries.sort_by_key(|b| std::cmp::Reverse(b.0));
    entries.into_iter().map(|(_, e)| e).collect()
}

pub fn create_zip_backup_sync<F>(
    st_dir: &Path,
    backup_dir: &Path,
    account: &str,
    custom_name: Option<&str>,
    mut on_progress: F,
) -> Result<BackupEntry, String>
where
    F: FnMut(u8, &str),
{
    if !is_safe_single_segment(account) {
        return Err("Invalid account folder name.".to_string());
    }

    let account_dir = st_dir.join("data").join(account);
    if !account_dir.is_dir() {
        return Err(format!("User data directory not found: {}", account_dir.display()));
    }

    fs::create_dir_all(backup_dir)
        .map_err(|e| format!("Failed to create backups directory: {e}"))?;

    let filename = if let Some(custom) = custom_name.map(str::trim).filter(|s| !s.is_empty()) {
        let clean = sanitize_filename_part(custom);
        if clean.is_empty() {
            return Err("Custom backup name contains no valid characters.".to_string());
        }
        let stem = if clean.starts_with("st_backup_") {
            clean
        } else {
            format!("st_backup_{clean}")
        };
        format!("{stem}.zip")
    } else {
        let ts = Local::now().format("%Y-%m-%d_%H-%M-%S");
        format!("st_backup_{account}_{ts}.zip")
    };

    let dest_path = backup_dir.join(&filename);
    let temp_path = backup_dir.join(format!(".{filename}.tmp"));

    let mut files_to_pack: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(&account_dir).into_iter().filter_map(Result::ok) {
        if entry.file_type().is_file() {
            files_to_pack.push(entry.into_path());
        }
    }

    let total = files_to_pack.len().max(1);
    let zip_file =
        File::create(&temp_path).map_err(|e| format!("Failed to create backup archive: {e}"))?;
    let mut writer = ZipWriter::new(zip_file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut buffer = [0u8; 64 * 1024];
    for (idx, file_path) in files_to_pack.iter().enumerate() {
        let rel = file_path
            .strip_prefix(&account_dir)
            .map_err(|e| format!("Path error while archiving: {e}"))?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");

        writer
            .start_file(&rel_str, options)
            .map_err(|e| format!("Zip write error on {rel_str}: {e}"))?;

        let mut src = File::open(file_path)
            .map_err(|e| format!("Failed to open {}: {e}", file_path.display()))?;
        loop {
            let n = src
                .read(&mut buffer)
                .map_err(|e| format!("Failed to read {}: {e}", file_path.display()))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buffer[..n])
                .map_err(|e| format!("Failed writing to zip: {e}"))?;
        }

        if idx % 20 == 0 || idx + 1 == total {
            let pct = (((idx + 1) * 100) / total).min(99) as u8;
            on_progress(pct, &format!("Archiving {}/{} files...", idx + 1, files_to_pack.len()));
        }
    }

    writer
        .finish()
        .map_err(|e| format!("Failed to finalize backup archive: {e}"))?;

    if dest_path.exists() {
        let _ = fs::remove_file(&dest_path);
    }
    fs::rename(&temp_path, &dest_path)
        .map_err(|e| format!("Failed to save completed backup: {e}"))?;

    let meta = fs::metadata(&dest_path)
        .map_err(|e| format!("Failed to read backup metadata: {e}"))?;
    on_progress(100, "Backup created successfully");

    Ok(BackupEntry {
        filename,
        format: "zip".to_string(),
        size_bytes: meta.len(),
        created_at: Local::now().format("%Y-%m-%d %H:%M").to_string(),
        path: dest_path.to_string_lossy().to_string(),
    })
}

pub async fn create_backup(
    app: &AppHandle,
    state: &AppState,
    account: &str,
    custom_name: Option<String>,
) -> Result<BackupEntry, String> {
    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    let backup_dir = state.backup_dir();
    let _guard = state.acquire_task(app, "Creating Backup")?;

    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Creating backup for account `{account}`..."),
    );

    let app_clone = app.clone();
    let state_clone = state.clone_arc_state();
    let account_str = account.to_string();
    let entry = tokio::task::spawn_blocking(move || {
        create_zip_backup_sync(
            &st_dir,
            &backup_dir,
            &account_str,
            custom_name.as_deref(),
            |pct, step| {
                state_clone.emit_task_step(&app_clone, "Creating Backup", step, Some(pct));
            },
        )
    })
    .await
    .map_err(|e| format!("Backup worker failed: {e}"))??;

    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Backup saved to {}", entry.path),
    );
    Ok(entry)
}

pub fn extract_zip_safe(archive_path: &Path, staging_dir: &Path) -> Result<(), String> {
    let file = File::open(archive_path)
        .map_err(|e| format!("Failed to open backup archive: {e}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Failed reading ZIP entry #{i}: {e}"))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err("Unsafe path detected inside ZIP archive (Zip Slip blocked).".to_string());
        };
        let out_path = staging_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Failed creating directory {}: {e}", out_path.display()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating parent directory {}: {e}", parent.display())
                })?;
            }
            let mut out_file = File::create(&out_path)
                .map_err(|e| format!("Failed creating file {}: {e}", out_path.display()))?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Failed extracting {}: {e}", out_path.display()))?;
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst)
        .map_err(|e| format!("Failed creating directory {}: {e}", dst.display()))?;
    for entry in WalkDir::new(src).into_iter().filter_map(Result::ok) {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(src) else {
            continue;
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("Failed creating directory {}: {e}", target.display()))?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating parent directory {}: {e}", parent.display())
                })?;
            }
            fs::copy(path, &target)
                .map_err(|e| format!("Failed restoring file {}: {e}", target.display()))?;
        }
    }
    Ok(())
}

fn resolve_extracted_root(staging_dir: &Path, target_account: &str) -> PathBuf {
    let data_nested = staging_dir.join("data");
    if data_nested.is_dir() {
        let exact = data_nested.join(target_account);
        if exact.is_dir() {
            return exact;
        }
        if let Ok(mut rd) = fs::read_dir(&data_nested) {
            let dirs: Vec<PathBuf> = rd
                .by_ref()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            if dirs.len() == 1 {
                return dirs[0].clone();
            }
        }
        return data_nested;
    }

    let exact_root = staging_dir.join(target_account);
    if exact_root.is_dir() && !staging_dir.join("settings.json").is_file() {
        return exact_root;
    }

    staging_dir.to_path_buf()
}

pub fn finalize_restore_from_staging(
    staging_dir: &Path,
    st_dir: &Path,
    target_account: &str,
) -> Result<(), String> {
    let source_root = resolve_extracted_root(staging_dir, target_account);
    let dest_account_dir = st_dir.join("data").join(target_account);
    copy_dir_recursive(&source_root, &dest_account_dir)
}

pub async fn restore_backup(
    app: &AppHandle,
    state: &AppState,
    filename: &str,
    target_account: &str,
) -> Result<(), String> {
    if !is_safe_single_segment(filename) || !is_safe_single_segment(target_account) {
        return Err("Invalid backup filename or target account.".to_string());
    }

    let st_dir = state
        .st_path()
        .ok_or_else(|| "SillyTavern directory is not configured.".to_string())?;
    let backup_dir = state.backup_dir();
    let archive_path = backup_dir.join(filename);
    if !archive_path.is_file() {
        return Err(format!("Backup file not found: {filename}"));
    }

    let _guard = state.acquire_task(app, "Restoring Backup")?;

    if matches!(
        state.get_server_status(),
        ServerStatus::Running { .. } | ServerStatus::Starting | ServerStatus::InstallingDeps
    ) {
        state.emit_log(
            app,
            "tasks",
            "stdout",
            "Stopping SillyTavern before restoring backup...",
        );
        stop_server(app, state).await?;
    }

    let ts = Local::now().format("%Y%m%d_%H%M%S");
    let staging_dir = st_dir.join("data").join(format!(".restore_tmp_{ts}"));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed creating restore staging folder: {e}"))?;

    state.emit_task_step(app, "Restoring Backup", "Extracting archive...", Some(35));
    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Restoring `{filename}` into account `{target_account}`..."),
    );

    let ext = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let extract_res = if ext == "zip" {
        let arch = archive_path.clone();
        let stg = staging_dir.clone();
        tokio::task::spawn_blocking(move || extract_zip_safe(&arch, &stg))
            .await
            .map_err(|e| format!("Restore worker failed: {e}"))?
    } else if ext == "7z" {
        let arch_str = archive_path.to_string_lossy().to_string();
        let out_arg = format!("-o{}", staging_dir.to_string_lossy());
        let res = run_streaming_command(
            app,
            state,
            "tasks",
            "7z",
            &["x", &arch_str, &out_arg, "-aoa"],
            None,
            &[],
        )
        .await;
        match res {
            Ok(out) if out.success => Ok(()),
            Ok(out) => Err(format!("7-Zip extraction failed (exit code {}).", out.exit_code)),
            Err(e) => Err(format!(
                "Cannot restore legacy .7z backup because 7-Zip (`7z`) is not installed or not in PATH: {e}"
            )),
        }
    } else {
        Err("Unsupported backup format.".to_string())
    };

    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    state.emit_task_step(app, "Restoring Backup", "Applying restored data...", Some(75));
    let st_clone = st_dir.clone();
    let stg_clone = staging_dir.clone();
    let acc_clone = target_account.to_string();
    let apply_res = tokio::task::spawn_blocking(move || {
        finalize_restore_from_staging(&stg_clone, &st_clone, &acc_clone)
    })
    .await
    .map_err(|e| format!("Restore copy worker failed: {e}"))?;

    let _ = fs::remove_dir_all(&staging_dir);
    apply_res?;

    state.emit_log(
        app,
        "tasks",
        "stdout",
        &format!("Backup `{filename}` restored successfully."),
    );
    Ok(())
}

pub fn delete_backup(backup_dir: &Path, filename: &str) -> Result<(), String> {
    if !is_safe_single_segment(filename) {
        return Err("Invalid backup filename.".to_string());
    }
    let path = backup_dir.join(filename);
    if !path.is_file() {
        return Err("Backup file does not exist.".to_string());
    }
    fs::remove_file(&path).map_err(|e| format!("Failed to delete backup: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn accounts_and_zip_backup_restore_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let st_dir = tmp.path().join("SillyTavern");
        let backup_dir = tmp.path().join("SillyTavern-backups");

        fs::create_dir_all(st_dir.join("data").join("default-user").join("chats")).unwrap();
        fs::create_dir_all(st_dir.join("data").join("_cache")).unwrap();
        fs::create_dir_all(st_dir.join("data").join("_uploads")).unwrap();
        fs::write(
            st_dir.join("data").join("default-user").join("settings.json"),
            r#"{"theme":"dark"}"#,
        )
        .unwrap();
        fs::write(
            st_dir
                .join("data")
                .join("default-user")
                .join("chats")
                .join("chat1.jsonl"),
            "hello world",
        )
        .unwrap();

        let accounts = list_user_accounts(&st_dir);
        assert_eq!(accounts, vec!["default-user".to_string()]);

        let created =
            create_zip_backup_sync(&st_dir, &backup_dir, "default-user", Some("test_snap"), |_, _| {})
                .unwrap();
        assert_eq!(created.filename, "st_backup_test_snap.zip");
        assert!(created.size_bytes > 0);

        let listed = list_backups(&backup_dir);
        assert_eq!(listed.len(), 1);

        // Delete original user file, then restore into the same account
        fs::remove_file(st_dir.join("data").join("default-user").join("settings.json")).unwrap();
        let staging = tmp.path().join("staging");
        fs::create_dir_all(&staging).unwrap();
        extract_zip_safe(&backup_dir.join(&created.filename), &staging).unwrap();
        finalize_restore_from_staging(&staging, &st_dir, "default-user").unwrap();

        let restored =
            fs::read_to_string(st_dir.join("data").join("default-user").join("settings.json"))
                .unwrap();
        assert_eq!(restored, r#"{"theme":"dark"}"#);
    }
}
