use crate::services::config;
use chrono::{Duration as ChronoDuration, Local};
use rcgen::{CertificateParams, DnType, KeyPair};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use time::{Duration as TimeDuration, OffsetDateTime};

#[derive(Debug, Clone, Serialize)]
pub struct SslStatus {
    pub exists: bool,
    pub cert_path: String,
    pub key_path: String,
    pub info_path: String,
    pub expiration_date: Option<String>,
    pub config_ssl_enabled: bool,
}

fn certs_dir(st_dir: &Path) -> PathBuf {
    st_dir.join("certs")
}

pub fn get_ssl_status(st_dir: &Path) -> SslStatus {
    let dir = certs_dir(st_dir);
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("privkey.pem");
    let info_path = dir.join("SillyTavernSSLInfo.txt");

    let exists = cert_path.is_file() && key_path.is_file();
    let expiration_date = if info_path.is_file() {
        fs::read_to_string(&info_path).ok().and_then(|content| {
            content.lines().find_map(|line| {
                line.split("SSL Expiration Date")
                    .nth(1)
                    .and_then(|rest| rest.split(':').nth(1))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
        })
    } else {
        None
    };

    let (_, config_ssl_enabled) = config::read_port_and_ssl(st_dir);

    SslStatus {
        exists,
        cert_path: cert_path.to_string_lossy().to_string(),
        key_path: key_path.to_string_lossy().to_string(),
        info_path: info_path.to_string_lossy().to_string(),
        expiration_date,
        config_ssl_enabled,
    }
}

pub fn generate_ssl_cert(st_dir: &Path) -> Result<SslStatus, String> {
    let dir = certs_dir(st_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create certs directory: {e}"))?;

    let mut params =
        CertificateParams::new(vec!["127.0.0.1".to_string(), "localhost".to_string()])
            .map_err(|e| format!("Failed to create certificate parameters: {e}"))?;
    params
        .distinguished_name
        .push(DnType::CommonName, "127.0.0.1");

    let now = OffsetDateTime::now_utc();
    params.not_before = now;
    params.not_after = now + TimeDuration::days(825);

    let key_pair =
        KeyPair::generate().map_err(|e| format!("Failed to generate RSA/ECDSA key pair: {e}"))?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| format!("Failed to self-sign certificate: {e}"))?;

    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("privkey.pem");
    let info_path = dir.join("SillyTavernSSLInfo.txt");

    fs::write(&cert_path, cert.pem())
        .map_err(|e| format!("Failed to write cert.pem: {e}"))?;
    fs::write(&key_path, key_pair.serialize_pem())
        .map_err(|e| format!("Failed to write privkey.pem: {e}"))?;

    let exp_date = (Local::now() + ChronoDuration::days(825))
        .format("%m/%d/%Y")
        .to_string();
    let info_body = format!(
        "{}\n{}\nSSL Expiration Date (mm/dd/yyyy): {}\n",
        cert_path.to_string_lossy(),
        key_path.to_string_lossy(),
        exp_date
    );
    fs::write(&info_path, info_body)
        .map_err(|e| format!("Failed to write SillyTavernSSLInfo.txt: {e}"))?;

    let _ = config::set_ssl_enabled_flag(st_dir, true);

    Ok(get_ssl_status(st_dir))
}

pub fn delete_ssl_cert(st_dir: &Path) -> Result<SslStatus, String> {
    let dir = certs_dir(st_dir);
    for file_name in ["cert.pem", "privkey.pem", "SillyTavernSSLInfo.txt"] {
        let p = dir.join(file_name);
        if p.is_file() {
            fs::remove_file(&p)
                .map_err(|e| format!("Failed to delete {}: {e}", p.display()))?;
        }
    }

    if dir.is_dir() {
        let is_empty = fs::read_dir(&dir)
            .map(|mut it| it.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = fs::remove_dir(&dir);
        }
    }

    let _ = config::set_ssl_enabled_flag(st_dir, false);
    Ok(get_ssl_status(st_dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn generates_reads_and_deletes_ssl_certificate() {
        let tmp = TempDir::new().unwrap();
        let st_dir = tmp.path();
        fs::write(st_dir.join("config.yaml"), "port: 8000\nssl:\n  enabled: false\n").unwrap();

        let status_before = get_ssl_status(st_dir);
        assert!(!status_before.exists);

        let generated = generate_ssl_cert(st_dir).unwrap();
        assert!(generated.exists);
        assert!(generated.expiration_date.is_some());
        assert!(generated.config_ssl_enabled);
        assert!(st_dir.join("certs").join("cert.pem").is_file());
        assert!(st_dir.join("certs").join("privkey.pem").is_file());

        let deleted = delete_ssl_cert(st_dir).unwrap();
        assert!(!deleted.exists);
        assert!(!deleted.config_ssl_enabled);
    }
}
