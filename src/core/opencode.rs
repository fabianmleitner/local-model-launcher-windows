use crate::core::engine::{base_url, max_output_tokens, MODEL_ID};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const PROVIDER_ID: &str = "localstarter";
pub const MODEL_REFERENCE: &str = "localstarter/local";
pub const API_KEY_PLACEHOLDER: &str = "local";
pub const PACKAGE_NAME: &str = "@opencode/ai/providers/openai-compatible";
pub const SCHEMA_URL: &str = "https://opencode.ai/config.json";
pub const DEFAULT_MODEL_NAME: &str = "Local Model Launcher";

pub fn base_url_string(port: u16) -> String {
    base_url(port)
}

/// Ready-to-paste provider block for `~/.config/opencode/opencode.jsonc`.
pub fn config_json(port: u16, context_size: usize, model_name: &str) -> String {
    let output_limit = max_output_tokens(context_size);
    let trimmed = model_name.trim();
    let display_name = if trimmed.is_empty() {
        DEFAULT_MODEL_NAME
    } else {
        trimmed
    };

    let root = serde_json::json!({
        "$schema": SCHEMA_URL,
        "providers": {
            PROVIDER_ID: {
                "name": "Local Model Launcher",
                "package": PACKAGE_NAME,
                "settings": {
                    "baseURL": base_url_string(port),
                    "apiKey": API_KEY_PLACEHOLDER
                },
                "models": {
                    MODEL_ID: {
                        "name": display_name,
                        "capabilities": {
                            "tools": true
                        },
                        "limit": {
                            "context": context_size,
                            "output": output_limit
                        }
                    }
                }
            }
        }
    });

    serde_json::to_string_pretty(&root).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCodeUndoState {
    pub file_path: String,
    pub created_file: bool,
    pub added_schema: bool,
    pub set_default_model: bool,
    pub previous_model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeInstallResult {
    pub file_path: PathBuf,
    #[cfg_attr(not(test), allow(dead_code))]
    pub backup_path: Option<PathBuf>,
    pub created_file: bool,
    pub set_as_default_model: bool,
    pub previous_model: Option<String>,
    pub added_schema: bool,
}

impl OpenCodeInstallResult {
    pub fn to_undo_state(&self) -> OpenCodeUndoState {
        OpenCodeUndoState {
            file_path: self.file_path.to_string_lossy().into_owned(),
            created_file: self.created_file,
            added_schema: self.added_schema,
            set_default_model: self.set_as_default_model,
            previous_model: self.previous_model.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct OpenCodeUninstallResult {
    pub file_path: PathBuf,
    pub removed_provider: bool,
    pub deleted_file: bool,
}

pub fn default_opencode_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(".config")
        .join("opencode")
}

pub fn load_undo_state(path: &Path) -> Option<OpenCodeUndoState> {
    let data = fs::read_to_string(path).ok()?;
    serde_json::from_str(&data).ok()
}

pub fn save_undo_state(state: &OpenCodeUndoState, path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, format!("{json}\n")).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }
}

pub fn clear_undo_state(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Merges the Local Model Launcher provider into `~/.config/opencode/opencode.json(c)`.
pub fn install_config(
    port: u16,
    context_size: usize,
    model_name: &str,
    directory: Option<&Path>,
    create_backup: bool,
    set_default_if_missing: bool,
) -> Result<OpenCodeInstallResult, String> {
    let config_dir = directory
        .map(Path::to_path_buf)
        .unwrap_or_else(default_opencode_dir);
    fs::create_dir_all(&config_dir)
        .map_err(|e| format!("Could not create {}: {e}", config_dir.display()))?;

    let json_path = config_dir.join("opencode.json");
    let jsonc_path = config_dir.join("opencode.jsonc");
    let has_json = json_path.exists();
    let has_jsonc = jsonc_path.exists();

    if has_json && has_jsonc {
        return Err(
            "Both opencode.json and opencode.jsonc exist. Keep one of them and try again."
                .to_string(),
        );
    }

    let existed = has_json || has_jsonc;
    let target_path = if has_json { json_path } else { jsonc_path };

    let original_bytes = if existed {
        Some(
            fs::read(&target_path)
                .map_err(|e| format!("Could not read {}: {e}", target_path.display()))?,
        )
    } else {
        None
    };

    let mut root: Map<String, Value> = Map::new();
    if let Some(ref bytes) = original_bytes {
        let text = String::from_utf8_lossy(bytes);
        let stripped = strip_jsonc(&text);
        if !stripped.trim().is_empty() {
            let parsed: Value = serde_json::from_str(&stripped).map_err(|e| {
                format!(
                    "{} is not a valid OpenCode config: {e}",
                    target_path.file_name().unwrap_or_default().to_string_lossy()
                )
            })?;
            let Some(obj) = parsed.as_object() else {
                return Err(format!(
                    "{} top-level value must be an object.",
                    target_path.file_name().unwrap_or_default().to_string_lossy()
                ));
            };
            root = obj.clone();
        }
    }

    let generated: Value = serde_json::from_str(&config_json(port, context_size, model_name))
        .map_err(|e| format!("Internal error generating config: {e}"))?;
    let provider_entry = generated["providers"][PROVIDER_ID].clone();

    let mut providers = match root.get("providers") {
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return Err(format!(
                "“providers” in {} is not an object.",
                target_path.file_name().unwrap_or_default().to_string_lossy()
            ))
        }
        None => Map::new(),
    };

    providers.insert(PROVIDER_ID.to_string(), provider_entry);
    root.insert("providers".to_string(), Value::Object(providers));

    let added_schema = !root.contains_key("$schema");
    if added_schema {
        root.insert("$schema".to_string(), Value::String(SCHEMA_URL.to_string()));
    }

    let previous_model = root
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let mut set_as_default_model = false;
    if set_default_if_missing && previous_model.is_none() {
        root.insert(
            "model".to_string(),
            Value::String(MODEL_REFERENCE.to_string()),
        );
        set_as_default_model = true;
    }

    let output = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("Failed to serialize OpenCode config: {e}"))?;

    let mut backup_path = None;
    if create_backup {
        if let Some(ref bytes) = original_bytes {
            let mut bak = target_path.as_os_str().to_os_string();
            bak.push(".bak");
            let bak_path = PathBuf::from(bak);
            fs::write(&bak_path, bytes)
                .map_err(|e| format!("Could not write backup {}: {e}", bak_path.display()))?;
            backup_path = Some(bak_path);
        }
    }

    let tmp_path = target_path.with_extension("tmp");
    fs::write(&tmp_path, format!("{output}\n"))
        .map_err(|e| format!("Could not write {}: {e}", target_path.display()))?;
    fs::rename(&tmp_path, &target_path)
        .map_err(|e| format!("Could not update {}: {e}", target_path.display()))?;

    Ok(OpenCodeInstallResult {
        file_path: target_path,
        backup_path,
        created_file: !existed,
        set_as_default_model,
        previous_model,
        added_schema,
    })
}

/// Restores the OpenCode config using the recorded undo state.
pub fn uninstall_config(undo: &OpenCodeUndoState) -> Option<OpenCodeUninstallResult> {
    let file_path = PathBuf::from(&undo.file_path);
    let raw = fs::read_to_string(&file_path).ok()?;
    let stripped = strip_jsonc(&raw);
    let parsed: Value = serde_json::from_str(&stripped).ok()?;
    let mut root = parsed.as_object()?.clone();

    let mut removed_provider = false;
    if let Some(Value::Object(mut providers)) = root.remove("providers") {
        let is_ours = providers
            .get(PROVIDER_ID)
            .and_then(Value::as_object)
            .and_then(|p| p.get("package"))
            .and_then(Value::as_str)
            == Some(PACKAGE_NAME);
        if is_ours {
            providers.remove(PROVIDER_ID);
            removed_provider = true;
        }
        if !providers.is_empty() {
            root.insert("providers".to_string(), Value::Object(providers));
        }
    }

    if undo.added_schema
        && root.get("$schema").and_then(Value::as_str) == Some(SCHEMA_URL)
    {
        root.remove("$schema");
    }

    if undo.set_default_model
        && root.get("model").and_then(Value::as_str) == Some(MODEL_REFERENCE)
    {
        if let Some(prev) = undo
            .previous_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            root.insert("model".to_string(), Value::String(prev.to_string()));
        } else {
            root.remove("model");
        }
    }

    finish_removal(root, file_path, removed_provider)
}

/// Best-effort cleanup on startup if a previous run crashed without clearing the config.
pub fn remove_managed_provider(directory: Option<&Path>) -> Option<OpenCodeUninstallResult> {
    let config_dir = directory
        .map(Path::to_path_buf)
        .unwrap_or_else(default_opencode_dir);
    let json_path = config_dir.join("opencode.json");
    let jsonc_path = config_dir.join("opencode.jsonc");
    let has_json = json_path.exists();
    let has_jsonc = jsonc_path.exists();
    if has_json == has_jsonc {
        return None;
    }
    let file_path = if has_json { json_path } else { jsonc_path };
    let raw = fs::read_to_string(&file_path).ok()?;
    let parsed: Value = serde_json::from_str(&strip_jsonc(&raw)).ok()?;
    let mut root = parsed.as_object()?.clone();

    let mut providers = root.get("providers")?.as_object()?.clone();
    let is_ours = providers
        .get(PROVIDER_ID)
        .and_then(Value::as_object)
        .and_then(|p| p.get("package"))
        .and_then(Value::as_str)
        == Some(PACKAGE_NAME);
    if !is_ours {
        return None;
    }

    providers.remove(PROVIDER_ID);
    if providers.is_empty() {
        root.remove("providers");
    } else {
        root.insert("providers".to_string(), Value::Object(providers));
    }

    if root.get("model").and_then(Value::as_str) == Some(MODEL_REFERENCE) {
        root.remove("model");
    }
    if root.len() == 1 && root.get("$schema").and_then(Value::as_str) == Some(SCHEMA_URL) {
        root.remove("$schema");
    }

    finish_removal(root, file_path, true)
}

fn finish_removal(
    root: Map<String, Value>,
    file_path: PathBuf,
    removed_provider: bool,
) -> Option<OpenCodeUninstallResult> {
    if root.is_empty() {
        fs::remove_file(&file_path).ok()?;
        return Some(OpenCodeUninstallResult {
            file_path,
            removed_provider,
            deleted_file: true,
        });
    }
    let output = serde_json::to_string_pretty(&Value::Object(root)).ok()?;
    let tmp = file_path.with_extension("tmp");
    fs::write(&tmp, format!("{output}\n")).ok()?;
    fs::rename(&tmp, &file_path).ok()?;
    Some(OpenCodeUninstallResult {
        file_path,
        removed_provider,
        deleted_file: false,
    })
}

/// Minimal JSONC sanitizer: strips `//` and `/* ... */` comments and trailing commas outside strings.
pub fn strip_jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut without_comments = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < chars.len() {
        let ch = chars[i];
        if in_string {
            without_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            without_comments.push(ch);
            i += 1;
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' && chars[i] != '\r' {
                i += 1;
            }
            continue;
        }
        if ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' || chars[i] == '\r' {
                    without_comments.push(chars[i]);
                }
                i += 1;
            }
            i = (i + 2).min(chars.len());
            without_comments.push(' ');
            continue;
        }
        without_comments.push(ch);
        i += 1;
    }

    let cleaned: Vec<char> = without_comments.chars().collect();
    let mut result = String::with_capacity(cleaned.len());
    i = 0;
    in_string = false;
    escaped = false;

    while i < cleaned.len() {
        let ch = cleaned[i];
        if in_string {
            result.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            result.push(ch);
            i += 1;
            continue;
        }
        if ch == ',' {
            let mut look = i + 1;
            while look < cleaned.len() && cleaned[look].is_whitespace() {
                look += 1;
            }
            if look < cleaned.len() && (cleaned[look] == '}' || cleaned[look] == ']') {
                i += 1;
                continue;
            }
        }
        result.push(ch);
        i += 1;
    }

    result.trim_start_matches('\u{FEFF}').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn install_and_uninstall_roundtrip_creates_and_deletes_file() {
        let dir = tempdir().unwrap();
        let res = install_config(12345, 16384, "Qwen3 8B · Q4_K_M", Some(dir.path()), true, true)
            .unwrap();
        assert!(res.created_file);
        assert!(res.set_as_default_model);
        assert!(res.file_path.exists());

        let undo = res.to_undo_state();
        let removed = uninstall_config(&undo).unwrap();
        assert!(removed.removed_provider);
        assert!(removed.deleted_file);
        assert!(!res.file_path.exists());
    }

    #[test]
    fn preserves_existing_providers_and_creates_backup() {
        let dir = tempdir().unwrap();
        let cfg = dir.path().join("opencode.jsonc");
        fs::write(
            &cfg,
            r#"{
              // user comment
              "model": "openai/gpt-5",
              "providers": {
                "openai": { "name": "OpenAI" },
              },
            }"#,
        )
        .unwrap();

        let res = install_config(12345, 32768, "Gemma 3 12B", Some(dir.path()), true, true).unwrap();
        assert!(!res.created_file);
        assert!(!res.set_as_default_model);
        assert!(res.backup_path.as_ref().unwrap().exists());

        let undo = res.to_undo_state();
        let removed = uninstall_config(&undo).unwrap();
        assert!(!removed.deleted_file);
        let content = fs::read_to_string(&cfg).unwrap();
        assert!(content.contains("openai/gpt-5"));
        assert!(!content.contains("localstarter"));
    }
}
