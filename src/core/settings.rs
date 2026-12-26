use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_PORT: u16 = 12345;
pub const DEFAULT_CONTEXT_SIZE: usize = 16384;
pub const CONTEXT_OPTIONS: [usize; 5] = [16384, 32768, 65536, 131072, 262144];

/// Controls `--n-gpu-layers` passed to `llama-server.exe`.
///
/// - `Auto` (`"auto"`): Automatically offloads as many layers as fit into
///   NVIDIA/Vulkan VRAM and keeps the remainder in system RAM.
/// - `AllGpu` (`"999"`): Offloads all layers to GPU VRAM.
/// - `CpuOnly` (`"0"`): Pure CPU / system RAM hosting (no VRAM used).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GpuOffloadMode {
    #[default]
    Auto,
    AllGpu,
    CpuOnly,
}

impl GpuOffloadMode {
    pub const ALL: [GpuOffloadMode; 3] = [
        GpuOffloadMode::Auto,
        GpuOffloadMode::AllGpu,
        GpuOffloadMode::CpuOnly,
    ];

    pub fn cli_value(self) -> &'static str {
        match self {
            GpuOffloadMode::Auto => "auto",
            GpuOffloadMode::AllGpu => "999",
            GpuOffloadMode::CpuOnly => "0",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub library_folders: Vec<String>,
    #[serde(default)]
    pub selected_model_id: Option<String>,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_context_size")]
    pub context_size: usize,
    #[serde(default)]
    pub gpu_offload: GpuOffloadMode,
    #[serde(default)]
    pub custom_llama_server_path: Option<String>,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_context_size() -> usize {
    DEFAULT_CONTEXT_SIZE
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            library_folders: Vec::new(),
            selected_model_id: None,
            port: DEFAULT_PORT,
            context_size: DEFAULT_CONTEXT_SIZE,
            gpu_offload: GpuOffloadMode::Auto,
            custom_llama_server_path: None,
        }
    }
}

impl AppSettings {
    pub fn port_is_valid(&self) -> bool {
        self.port >= 1024
    }

    /// Loads settings from disk, falling back to defaults for missing or invalid fields.
    pub fn load(path: &Path) -> Self {
        let Ok(data) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut settings) = serde_json::from_str::<AppSettings>(&data) else {
            return Self::default();
        };
        if !settings.port_is_valid() {
            settings.port = DEFAULT_PORT;
        }
        if settings.context_size < 1024 {
            settings.context_size = DEFAULT_CONTEXT_SIZE;
        }
        let deduped: BTreeSet<String> = settings
            .library_folders
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
        settings.library_folders = deduped.into_iter().collect();
        settings
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, format!("{json}\n"))?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub struct AppPaths;

impl AppPaths {
    pub fn support_dir() -> PathBuf {
        dirs::data_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("LocalStarter")
    }

    pub fn settings_path() -> PathBuf {
        Self::support_dir().join("settings.json")
    }

    pub fn engine_record_path() -> PathBuf {
        Self::support_dir().join("engine.json")
    }

    pub fn opencode_integration_path() -> PathBuf {
        Self::support_dir().join("opencode-integration.json")
    }

    pub fn log_path() -> PathBuf {
        Self::support_dir().join("engine.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn defaults_and_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");

        let mut settings = AppSettings::default();
        assert_eq!(settings.port, 12345);
        assert_eq!(settings.context_size, 16384);
        assert_eq!(settings.gpu_offload, GpuOffloadMode::Auto);

        settings.library_folders = vec!["D:\\Models".into(), "C:\\AI".into(), "D:\\Models".into()];
        settings.port = 18080;
        settings.gpu_offload = GpuOffloadMode::CpuOnly;
        settings.save(&path).unwrap();

        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.port, 18080);
        assert_eq!(loaded.gpu_offload, GpuOffloadMode::CpuOnly);
        assert_eq!(loaded.library_folders, vec!["C:\\AI", "D:\\Models"]);
    }

    #[test]
    fn invalid_values_fall_back_to_defaults() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"port": 80, "contextSize": 100}"#).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.port, DEFAULT_PORT);
        assert_eq!(loaded.context_size, DEFAULT_CONTEXT_SIZE);
    }
}
