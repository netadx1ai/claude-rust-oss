//! `claude config` subcommand — view and modify settings.

use anyhow::{bail, Context, Result};

use claude_config::settings::SettingsManager;

use crate::cli::ConfigAction;

/// Run the `claude config` subcommand.
pub async fn run(action: &ConfigAction) -> Result<()> {
    match action {
        ConfigAction::Show => show_config().await,
        ConfigAction::Get { key } => get_config(key).await,
        ConfigAction::Set { key, value } => set_config(key, value).await,
        ConfigAction::ListFiles => list_files().await,
    }
}

/// Display the entire merged configuration as pretty-printed JSON.
async fn show_config() -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let settings_mgr = SettingsManager::load(&cwd)?;

    let json = serde_json::to_string_pretty(&settings_mgr.merged)
        .context("failed to serialize settings")?;
    println!("{json}");
    Ok(())
}

/// Get a single setting value by key.
async fn get_config(key: &str) -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let settings_mgr = SettingsManager::load(&cwd)?;

    // Serialize the merged settings to a JSON Value so we can do key lookup.
    let value = serde_json::to_value(&settings_mgr.merged)
        .context("failed to serialize settings")?;

    // Support dot-separated paths (e.g. "theme", "mcp_servers").
    let parts: Vec<&str> = key.split('.').collect();
    let mut current = &value;
    for part in &parts {
        // Try camelCase version as well since settings use camelCase serde.
        match current.get(part) {
            Some(v) => current = v,
            None => {
                // Try the camelCase variant.
                let camel = to_camel_case(part);
                match current.get(&camel) {
                    Some(v) => current = v,
                    None => {
                        println!("(not set)");
                        return Ok(());
                    }
                }
            }
        }
    }

    match current {
        serde_json::Value::String(s) => println!("{s}"),
        serde_json::Value::Null => println!("(not set)"),
        other => {
            let formatted = serde_json::to_string_pretty(other)?;
            println!("{formatted}");
        }
    }

    Ok(())
}

/// Set a single setting value in the user-tier settings file.
async fn set_config(key: &str, value: &str) -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let _settings_mgr = SettingsManager::load(&cwd)?;

    // Parse the value: try JSON first, then treat as string.
    let json_value: serde_json::Value = serde_json::from_str(value)
        .unwrap_or_else(|_| serde_json::Value::String(value.to_string()));

    // Load existing user settings file directly (not merged — we only modify user tier).
    let user_path = claude_config::dirs::settings_file();
    let mut user_obj: serde_json::Value = if user_path.exists() {
        let content = std::fs::read_to_string(&user_path)
            .context("failed to read user settings file")?;
        serde_json::from_str(&content).unwrap_or(serde_json::json!({}))
    } else {
        serde_json::json!({})
    };

    // Insert with camelCase key (matching serde serialization).
    let camel_key = to_camel_case(key);
    if let Some(map) = user_obj.as_object_mut() {
        if json_value.is_null() {
            map.remove(&camel_key);
        } else {
            map.insert(camel_key.clone(), json_value.clone());
        }
    } else {
        bail!("user settings file is not a JSON object");
    }

    // Write back.
    let formatted = serde_json::to_string_pretty(&user_obj)
        .context("failed to serialize user settings")?;
    std::fs::write(&user_path, formatted)
        .context("failed to write user settings file")?;

    if json_value.is_null() {
        println!("Removed {key}");
    } else {
        println!("Set {key} = {json_value}");
    }

    // Note: ConfigChange hook fires from the agent loop when it detects
    // settings have been modified. CLI config set operates outside the loop.
    Ok(())
}

/// List all settings files and their tiers.
async fn list_files() -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let settings_mgr = SettingsManager::load(&cwd)?;

    println!("Settings files (in merge order):\n");
    for (tier, path, _) in &settings_mgr.tiers {
        let exists = path.exists();
        let marker = if exists { "+" } else { "-" };
        println!("  [{marker}] {:?} — {}", tier, path.display());
    }
    println!();
    println!("  [+] = loaded, [-] = not found");
    Ok(())
}

/// Convert a snake_case key to camelCase.
fn to_camel_case(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut capitalize_next = false;
    for ch in s.chars() {
        if ch == '_' || ch == '-' {
            capitalize_next = true;
        } else if capitalize_next {
            result.extend(ch.to_uppercase());
            capitalize_next = false;
        } else {
            result.push(ch);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::to_camel_case;

    #[test]
    fn camel_case_single_word() {
        assert_eq!(to_camel_case("theme"), "theme");
    }

    #[test]
    fn camel_case_snake_case() {
        assert_eq!(to_camel_case("api_base_url"), "apiBaseUrl");
    }

    #[test]
    fn camel_case_kebab_case() {
        assert_eq!(to_camel_case("auto-update-enabled"), "autoUpdateEnabled");
    }

    #[test]
    fn camel_case_empty_string() {
        assert_eq!(to_camel_case(""), "");
    }

    #[test]
    fn camel_case_leading_underscore() {
        // Leading underscore produces uppercase first letter (edge case)
        assert_eq!(to_camel_case("_private"), "Private");
    }
}
