use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use uuid::Uuid;

pub const BRIDGE_PROFILE_NAME: &str = "Antigravity Bridge";

fn is_safe_account(account: &str) -> bool {
    !account.is_empty()
        && !account.contains("..")
        && !account.contains('/')
        && !account.contains('\\')
        && !account.contains(':')
}

/// Opt-in helper that creates or updates an `Antigravity Bridge` Connection Manager profile
/// inside `SillyTavern/data/<account>/settings.json`, writing `settings.json.bak` first.
pub fn upsert_st_connection_profile(
    st_dir: &Path,
    account: &str,
    base_url: &str,
    model: &str,
) -> Result<String, String> {
    upsert_st_connection_profile_with_seed(st_dir, account, base_url, model, false)
}

/// Creates or updates the `Antigravity Bridge` Connection Manager profile.
/// When `seed_from_default` is `true` and `data/<account>/settings.json` does not exist yet
/// (brand-new SillyTavern clone before first boot), copies `default/content/settings.json` first.
pub fn upsert_st_connection_profile_with_seed(
    st_dir: &Path,
    account: &str,
    base_url: &str,
    model: &str,
    seed_from_default: bool,
) -> Result<String, String> {
    if !is_safe_account(account) {
        return Err("Invalid SillyTavern account name.".to_string());
    }

    let acc_dir = st_dir.join("data").join(account);
    let settings_path = acc_dir.join("settings.json");
    if !settings_path.is_file() {
        if seed_from_default {
            let default_template = st_dir.join("default").join("content").join("settings.json");
            if !default_template.is_file() {
                return Err(format!(
                    "SillyTavern default settings template not found at {}.",
                    default_template.display()
                ));
            }
            fs::create_dir_all(&acc_dir)
                .map_err(|e| format!("Failed creating account directory {}: {e}", acc_dir.display()))?;
            fs::copy(&default_template, &settings_path).map_err(|e| {
                format!(
                    "Failed seeding {} from default template: {e}",
                    settings_path.display()
                )
            })?;
        } else {
            return Err(format!(
                "SillyTavern settings file not found at {}. Start SillyTavern at least once before adding a connection profile.",
                settings_path.display()
            ));
        }
    }

    let raw = fs::read_to_string(&settings_path)
        .map_err(|e| format!("Failed reading SillyTavern settings.json: {e}"))?;
    let mut root: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("SillyTavern settings.json is not valid JSON: {e}"))?;

    let Some(root_obj) = root.as_object_mut() else {
        return Err("SillyTavern settings.json root must be a JSON object.".to_string());
    };

    let ext_settings = root_obj
        .entry("extension_settings")
        .or_insert_with(|| json!({}));
    if !ext_settings.is_object() {
        *ext_settings = json!({});
    }
    let ext_obj = ext_settings.as_object_mut().expect("object ensured");

    let conn_mgr = ext_obj
        .entry("connectionManager")
        .or_insert_with(|| json!({ "enabled": true, "profiles": [] }));
    if !conn_mgr.is_object() {
        *conn_mgr = json!({ "enabled": true, "profiles": [] });
    }
    let conn_obj = conn_mgr.as_object_mut().expect("object ensured");
    conn_obj.insert("enabled".to_string(), Value::Bool(true));

    let profiles = conn_obj
        .entry("profiles")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !profiles.is_array() {
        *profiles = Value::Array(Vec::new());
    }
    let profiles_arr = profiles.as_array_mut().expect("array ensured");

    let clean_url = base_url.trim().trim_end_matches('/').to_string();
    let clean_model = model.trim().to_string();

    let mut updated_existing = false;
    for item in profiles_arr.iter_mut() {
        if item
            .get("name")
            .and_then(|v| v.as_str())
            .is_some_and(|n| n == BRIDGE_PROFILE_NAME)
        {
            if let Some(obj) = item.as_object_mut() {
                obj.insert("mode".to_string(), json!("cc"));
                obj.insert("api".to_string(), json!("custom"));
                obj.insert("api-url".to_string(), json!(clean_url));
                obj.insert("model".to_string(), json!(clean_model));
                updated_existing = true;
            }
            break;
        }
    }

    if !updated_existing {
        profiles_arr.push(json!({
            "id": Uuid::new_v4().to_string(),
            "mode": "cc",
            "name": BRIDGE_PROFILE_NAME,
            "api": "custom",
            "api-url": clean_url,
            "model": clean_model
        }));
    }

    let backup_path = settings_path.with_extension("json.bak");
    fs::copy(&settings_path, &backup_path)
        .map_err(|e| format!("Failed creating settings.json.bak: {e}"))?;

    let pretty = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("Failed serializing updated settings.json: {e}"))?;
    fs::write(&settings_path, pretty)
        .map_err(|e| format!("Failed writing updated settings.json: {e}"))?;

    Ok(if updated_existing {
        format!("Updated '{BRIDGE_PROFILE_NAME}' profile in account '{account}'.")
    } else {
        format!("Created '{BRIDGE_PROFILE_NAME}' profile in account '{account}'.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn upserts_connection_profile_preserving_existing_settings_and_creating_backup() {
        let tmp = TempDir::new().unwrap();
        let st_dir = tmp.path();
        let acc_dir = st_dir.join("data").join("default-user");
        fs::create_dir_all(&acc_dir).unwrap();
        fs::write(
            acc_dir.join("settings.json"),
            r#"{
              "theme": "Default",
              "extension_settings": {
                "other_ext": { "keep": true },
                "connectionManager": {
                  "profiles": [
                    { "id": "p1", "name": "My Existing Profile", "mode": "cc", "api": "openai" }
                  ]
                }
              }
            }"#,
        )
        .unwrap();

        let msg1 = upsert_st_connection_profile(
            st_dir,
            "default-user",
            "http://127.0.0.1:8045/v1",
            "gemini-4-neon",
        )
        .unwrap();
        assert!(msg1.contains("Created"));
        assert!(acc_dir.join("settings.json.bak").is_file());

        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(acc_dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(parsed["theme"], "Default");
        assert_eq!(parsed["extension_settings"]["other_ext"]["keep"], true);
        let profiles = parsed["extension_settings"]["connectionManager"]["profiles"]
            .as_array()
            .unwrap();
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0]["name"], "My Existing Profile");
        assert_eq!(profiles[1]["name"], BRIDGE_PROFILE_NAME);
        assert_eq!(profiles[1]["api"], "custom");
        assert_eq!(profiles[1]["api-url"], "http://127.0.0.1:8045/v1");

        // Second call updates in-place without duplicating
        let msg2 = upsert_st_connection_profile(
            st_dir,
            "default-user",
            "http://127.0.0.1:8090/v1",
            "gemini-4-carbon",
        )
        .unwrap();
        assert!(msg2.contains("Updated"));
        let parsed2: Value =
            serde_json::from_str(&fs::read_to_string(acc_dir.join("settings.json")).unwrap())
                .unwrap();
        let profiles2 = parsed2["extension_settings"]["connectionManager"]["profiles"]
            .as_array()
            .unwrap();
        assert_eq!(profiles2.len(), 2);
        assert_eq!(profiles2[1]["api-url"], "http://127.0.0.1:8090/v1");
        assert_eq!(profiles2[1]["model"], "gemini-4-carbon");
    }

    #[test]
    fn seeds_settings_from_default_template_on_fresh_install() {
        let tmp = TempDir::new().unwrap();
        let st_dir = tmp.path();
        let default_dir = st_dir.join("default").join("content");
        fs::create_dir_all(&default_dir).unwrap();
        fs::write(
            default_dir.join("settings.json"),
            r#"{"firstRun": true, "username": "User"}"#,
        )
        .unwrap();

        let msg = upsert_st_connection_profile_with_seed(
            st_dir,
            "default-user",
            "http://127.0.0.1:8045/v1",
            "gemini-4-neon",
            true,
        )
        .unwrap();
        assert!(msg.contains("Created"));

        let acc_dir = st_dir.join("data").join("default-user");
        assert!(acc_dir.join("settings.json").is_file());
        assert!(acc_dir.join("settings.json.bak").is_file());

        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(acc_dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(parsed["firstRun"], true);
        assert_eq!(
            parsed["extension_settings"]["connectionManager"]["profiles"][0]["name"],
            BRIDGE_PROFILE_NAME
        );
    }
}
