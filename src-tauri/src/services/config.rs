use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StVisualConfig {
    pub port: u16,
    pub listen: bool,
    pub ipv4: bool,
    pub ipv6: bool,
    pub whitelist_mode: bool,
    pub whitelist: Vec<String>,
    pub basic_auth_mode: bool,
    pub basic_auth_username: String,
    pub basic_auth_password: String,
    pub ssl_enabled: bool,
    pub ssl_cert_path: String,
    pub ssl_key_path: String,
    pub request_proxy_enabled: bool,
    pub request_proxy_url: String,
    pub browser_launch_enabled: bool,
    pub extensions_enabled: bool,
    pub extensions_auto_update: bool,
    pub enable_server_plugins: bool,
    pub lazy_load_characters: bool,
    pub enable_cors_proxy: bool,
    pub disable_csrf_protection: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StConfigDocument {
    pub exists: bool,
    pub from_default: bool,
    pub config_path: String,
    pub raw_yaml: String,
    pub visual: StVisualConfig,
}

pub fn active_config_path(st_dir: &Path) -> PathBuf {
    st_dir.join("config.yaml")
}

fn default_config_path(st_dir: &Path) -> PathBuf {
    st_dir.join("default").join("config.yaml")
}

fn get_val<'a>(root: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let mut current = root;
    for key in keys {
        current = current.as_mapping()?.get(Value::String((*key).to_string()))?;
    }
    Some(current)
}

fn get_bool(root: &Value, keys: &[&str], default: bool) -> bool {
    get_val(root, keys)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn get_u16(root: &Value, keys: &[&str], default: u16) -> u16 {
    get_val(root, keys)
        .and_then(|v| v.as_u64())
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(default)
}

fn get_string(root: &Value, keys: &[&str], default: &str) -> String {
    get_val(root, keys)
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .unwrap_or_else(|| default.to_string())
}

fn get_string_list(root: &Value, keys: &[&str]) -> Vec<String> {
    get_val(root, keys)
        .and_then(|v| v.as_sequence())
        .map(|seq| {
            seq.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn set_path(root: &mut Value, keys: &[&str], new_val: Value) {
    if keys.is_empty() {
        return;
    }
    if !root.is_mapping() {
        *root = Value::Mapping(Mapping::new());
    }
    let mut current = root;
    for key in &keys[..keys.len() - 1] {
        let map = current.as_mapping_mut().expect("mapping ensured");
        let k = Value::String((*key).to_string());
        if !map.contains_key(&k) || !map.get(&k).is_some_and(Value::is_mapping) {
            map.insert(k.clone(), Value::Mapping(Mapping::new()));
        }
        current = map.get_mut(&k).expect("inserted mapping exists");
    }
    if let Some(map) = current.as_mapping_mut() {
        let leaf = Value::String(keys[keys.len() - 1].to_string());
        map.insert(leaf, new_val);
    }
}

pub fn extract_visual_config(root: &Value) -> StVisualConfig {
    StVisualConfig {
        port: get_u16(root, &["port"], 8000),
        listen: get_bool(root, &["listen"], false),
        ipv4: get_bool(root, &["protocol", "ipv4"], true),
        ipv6: get_bool(root, &["protocol", "ipv6"], false),
        whitelist_mode: get_bool(root, &["whitelistMode"], true),
        whitelist: get_string_list(root, &["whitelist"]),
        basic_auth_mode: get_bool(root, &["basicAuthMode"], false),
        basic_auth_username: get_string(root, &["basicAuthUser", "username"], "user"),
        basic_auth_password: get_string(root, &["basicAuthUser", "password"], "password"),
        ssl_enabled: get_bool(root, &["ssl", "enabled"], false),
        ssl_cert_path: get_string(root, &["ssl", "certPath"], "./certs/cert.pem"),
        ssl_key_path: get_string(root, &["ssl", "keyPath"], "./certs/privkey.pem"),
        request_proxy_enabled: get_bool(root, &["requestProxy", "enabled"], false),
        request_proxy_url: get_string(root, &["requestProxy", "url"], ""),
        browser_launch_enabled: get_bool(root, &["browserLaunch", "enabled"], true),
        extensions_enabled: get_bool(root, &["extensions", "enabled"], true),
        extensions_auto_update: get_bool(root, &["extensions", "autoUpdate"], true),
        enable_server_plugins: get_bool(root, &["enableServerPlugins"], false),
        lazy_load_characters: get_bool(root, &["performance", "lazyLoadCharacters"], false),
        enable_cors_proxy: get_bool(root, &["enableCorsProxy"], false),
        disable_csrf_protection: get_bool(root, &["disableCsrfProtection"], false),
    }
}

pub fn read_port_and_ssl(st_dir: &Path) -> (u16, bool) {
    load_config(st_dir)
        .map(|doc| (doc.visual.port, doc.visual.ssl_enabled))
        .unwrap_or((8000, false))
}

pub fn load_config(st_dir: &Path) -> Result<StConfigDocument, String> {
    let active = active_config_path(st_dir);
    let default_cfg = default_config_path(st_dir);

    let (exists, from_default, raw_yaml) = if active.is_file() {
        let content = fs::read_to_string(&active)
            .map_err(|e| format!("Failed to read config.yaml: {e}"))?;
        (true, false, content)
    } else if default_cfg.is_file() {
        let content = fs::read_to_string(&default_cfg)
            .map_err(|e| format!("Failed to read default/config.yaml: {e}"))?;
        (false, true, content)
    } else {
        (false, false, "port: 8000\nlisten: false\n".to_string())
    };

    let parsed: Value = serde_yaml::from_str(&raw_yaml)
        .unwrap_or_else(|_| Value::Mapping(Mapping::new()));
    let visual = extract_visual_config(&parsed);

    Ok(StConfigDocument {
        exists,
        from_default,
        config_path: active.to_string_lossy().to_string(),
        raw_yaml,
        visual,
    })
}

fn backup_existing_config(config_path: &Path) -> Result<(), String> {
    if config_path.is_file() {
        let bak_path = config_path.with_extension("yaml.bak");
        fs::copy(config_path, &bak_path)
            .map_err(|e| format!("Failed to create config.yaml.bak: {e}"))?;
    }
    Ok(())
}

pub fn save_visual_config(st_dir: &Path, visual: &StVisualConfig) -> Result<StConfigDocument, String> {
    if visual.port == 0 {
        return Err("Port must be between 1 and 65535.".to_string());
    }
    let active = active_config_path(st_dir);
    let base_raw = if active.is_file() {
        fs::read_to_string(&active).map_err(|e| format!("Failed to read config.yaml: {e}"))?
    } else if default_config_path(st_dir).is_file() {
        fs::read_to_string(default_config_path(st_dir))
            .map_err(|e| format!("Failed to read default/config.yaml: {e}"))?
    } else {
        String::new()
    };

    let mut doc: Value = if base_raw.trim().is_empty() {
        Value::Mapping(Mapping::new())
    } else {
        serde_yaml::from_str(&base_raw)
            .map_err(|e| format!("Existing config.yaml is invalid YAML: {e}"))?
    };

    set_path(&mut doc, &["port"], Value::Number(visual.port.into()));
    set_path(&mut doc, &["listen"], Value::Bool(visual.listen));
    set_path(&mut doc, &["protocol", "ipv4"], Value::Bool(visual.ipv4));
    set_path(&mut doc, &["protocol", "ipv6"], Value::Bool(visual.ipv6));
    set_path(&mut doc, &["whitelistMode"], Value::Bool(visual.whitelist_mode));
    set_path(
        &mut doc,
        &["whitelist"],
        Value::Sequence(
            visual
                .whitelist
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| Value::String(s.to_string()))
                .collect(),
        ),
    );
    set_path(&mut doc, &["basicAuthMode"], Value::Bool(visual.basic_auth_mode));
    set_path(
        &mut doc,
        &["basicAuthUser", "username"],
        Value::String(visual.basic_auth_username.clone()),
    );
    set_path(
        &mut doc,
        &["basicAuthUser", "password"],
        Value::String(visual.basic_auth_password.clone()),
    );
    set_path(&mut doc, &["ssl", "enabled"], Value::Bool(visual.ssl_enabled));
    set_path(
        &mut doc,
        &["ssl", "certPath"],
        Value::String(visual.ssl_cert_path.clone()),
    );
    set_path(
        &mut doc,
        &["ssl", "keyPath"],
        Value::String(visual.ssl_key_path.clone()),
    );
    set_path(
        &mut doc,
        &["requestProxy", "enabled"],
        Value::Bool(visual.request_proxy_enabled),
    );
    set_path(
        &mut doc,
        &["requestProxy", "url"],
        Value::String(visual.request_proxy_url.clone()),
    );
    set_path(
        &mut doc,
        &["browserLaunch", "enabled"],
        Value::Bool(visual.browser_launch_enabled),
    );
    set_path(
        &mut doc,
        &["extensions", "enabled"],
        Value::Bool(visual.extensions_enabled),
    );
    set_path(
        &mut doc,
        &["extensions", "autoUpdate"],
        Value::Bool(visual.extensions_auto_update),
    );
    set_path(
        &mut doc,
        &["enableServerPlugins"],
        Value::Bool(visual.enable_server_plugins),
    );
    set_path(
        &mut doc,
        &["performance", "lazyLoadCharacters"],
        Value::Bool(visual.lazy_load_characters),
    );
    set_path(
        &mut doc,
        &["enableCorsProxy"],
        Value::Bool(visual.enable_cors_proxy),
    );
    set_path(
        &mut doc,
        &["disableCsrfProtection"],
        Value::Bool(visual.disable_csrf_protection),
    );

    let serialized = serde_yaml::to_string(&doc)
        .map_err(|e| format!("Failed to serialize updated config.yaml: {e}"))?;

    backup_existing_config(&active)?;
    fs::write(&active, &serialized).map_err(|e| format!("Failed to save config.yaml: {e}"))?;

    load_config(st_dir)
}

pub fn save_raw_config(st_dir: &Path, raw_yaml: &str) -> Result<StConfigDocument, String> {
    let parsed: Value = serde_yaml::from_str(raw_yaml)
        .map_err(|e| format!("YAML syntax error: {e}"))?;
    if !parsed.is_mapping() {
        return Err("Root of config.yaml must be a YAML mapping/object.".to_string());
    }

    let active = active_config_path(st_dir);
    backup_existing_config(&active)?;
    fs::write(&active, raw_yaml).map_err(|e| format!("Failed to save config.yaml: {e}"))?;

    load_config(st_dir)
}

pub fn set_ssl_enabled_flag(st_dir: &Path, enabled: bool) -> Result<(), String> {
    let mut doc = load_config(st_dir)?;
    doc.visual.ssl_enabled = enabled;
    if doc.visual.ssl_cert_path.trim().is_empty() {
        doc.visual.ssl_cert_path = "./certs/cert.pem".to_string();
    }
    if doc.visual.ssl_key_path.trim().is_empty() {
        doc.visual.ssl_key_path = "./certs/privkey.pem".to_string();
    }
    save_visual_config(st_dir, &doc.visual)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn loads_default_fallback_and_preserves_unknown_keys() {
        let tmp = TempDir::new().unwrap();
        let st_dir = tmp.path();
        fs::create_dir_all(st_dir.join("default")).unwrap();
        fs::write(
            st_dir.join("default").join("config.yaml"),
            "port: 8000\nlisten: false\ncustomUnknownSection:\n  keepMe: 42\n",
        )
        .unwrap();

        let doc = load_config(st_dir).unwrap();
        assert!(!doc.exists);
        assert!(doc.from_default);
        assert_eq!(doc.visual.port, 8000);

        let mut updated = doc.visual;
        updated.port = 8123;
        updated.listen = true;
        let saved = save_visual_config(st_dir, &updated).unwrap();
        assert!(saved.exists);
        assert_eq!(saved.visual.port, 8123);
        assert!(saved.visual.listen);
        assert!(saved.raw_yaml.contains("customUnknownSection"));
        assert!(saved.raw_yaml.contains("keepMe: 42"));

        // Saving again must create config.yaml.bak
        updated.port = 8124;
        save_visual_config(st_dir, &updated).unwrap();
        assert!(st_dir.join("config.yaml.bak").is_file());
    }

    #[test]
    fn rejects_invalid_raw_yaml() {
        let tmp = TempDir::new().unwrap();
        let res = save_raw_config(tmp.path(), "port: [unclosed");
        assert!(res.is_err());
    }
}
