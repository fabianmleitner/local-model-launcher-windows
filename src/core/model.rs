use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelFormat {
    #[serde(rename = "GGUF")]
    Gguf,
}

impl ModelFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            ModelFormat::Gguf => "GGUF",
        }
    }
}

/// One launchable local model. For GGUF `path` points at the first (or only) shard.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LocalModel {
    pub id: String,
    pub name: String,
    pub format: ModelFormat,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub root_path: PathBuf,
    pub quantization: Option<String>,
}

impl LocalModel {
    pub fn new(
        name: String,
        format: ModelFormat,
        path: PathBuf,
        size_bytes: u64,
        root_path: PathBuf,
        quantization: Option<String>,
    ) -> Self {
        let normalized_path = normalize_path(&path);
        let id = format!(
            "{}:{}",
            format.as_str().to_lowercase(),
            normalized_path.to_string_lossy()
        );
        Self {
            id,
            name,
            format,
            path: normalized_path,
            size_bytes,
            root_path: normalize_path(&root_path),
            quantization,
        }
    }

    /// e.g. `"Qwen3 8B · Q4_K_M"`
    pub fn display_name(&self) -> String {
        match &self.quantization {
            Some(q) if !q.is_empty() => format!("{} · {}", self.name, q),
            _ => self.name.clone(),
        }
    }
}

pub fn normalize_path(path: &Path) -> PathBuf {
    // Strip Windows extended-length prefix \\?\ if canonicalize produces it.
    match std::fs::canonicalize(path) {
        Ok(canon) => {
            let s = canon.to_string_lossy();
            if let Some(stripped) = s.strip_prefix(r"\\?\") {
                PathBuf::from(stripped)
            } else {
                canon
            }
        }
        Err(_) => path.to_path_buf(),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    const MB: f64 = KB * 1000.0;
    const GB: f64 = MB * 1000.0;
    const TB: f64 = GB * 1000.0;

    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
