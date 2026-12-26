use crate::core::model::{normalize_path, LocalModel, ModelFormat};
use crate::core::naming::{gguf_display_name, read_gguf_general_metadata};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Scans all configured library folders and returns launchable GGUF models,
/// deduplicated by canonical path and sorted case-insensitively by display name.
pub fn scan_roots(roots: &[PathBuf]) -> Vec<LocalModel> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    for root in roots {
        for model in scan_root(root) {
            if seen.insert(model.id.clone()) {
                result.push(model);
            }
        }
    }

    result.sort_by(|a, b| {
        let cmp = a
            .display_name()
            .to_lowercase()
            .cmp(&b.display_name().to_lowercase());
        if cmp != std::cmp::Ordering::Equal {
            cmp
        } else {
            a.path.cmp(&b.path)
        }
    });

    result
}

pub fn scan_root(root: &Path) -> Vec<LocalModel> {
    let root_norm = normalize_path(root);
    if !root_norm.is_dir() {
        return Vec::new();
    }

    let mut files_by_dir: HashMap<PathBuf, HashMap<String, u64>> = HashMap::new();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    collect_files(&root_norm, &mut visited_dirs, &mut files_by_dir);

    scan_gguf(&files_by_dir, &root_norm)
}

fn collect_files(
    dir: &Path,
    visited_dirs: &mut HashSet<PathBuf>,
    out: &mut HashMap<PathBuf, HashMap<String, u64>>,
) {
    let dir_norm = normalize_path(dir);
    if !visited_dirs.insert(dir_norm.clone()) {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir_norm) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_files(&path, visited_dirs, out);
        } else if file_type.is_file() {
            if let Ok(meta) = entry.metadata() {
                out.entry(dir_norm.clone())
                    .or_default()
                    .insert(name_str.into_owned(), meta.len());
            }
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
struct SplitGroupKey {
    prefix: String,
    total: usize,
}

fn scan_gguf(
    files_by_dir: &HashMap<PathBuf, HashMap<String, u64>>,
    root_path: &Path,
) -> Vec<LocalModel> {
    let mut models = Vec::new();

    for (directory, files) in files_by_dir {
        let mut single_files = Vec::new();
        let mut split_groups: HashMap<SplitGroupKey, HashMap<usize, String>> = HashMap::new();

        for name in files.keys() {
            if !name.to_lowercase().ends_with(".gguf") {
                continue;
            }
            if is_projector(name) {
                continue;
            }
            if let Some((key, part)) = split_info(name) {
                split_groups.entry(key).or_default().insert(part, name.clone());
            } else {
                single_files.push(name.clone());
            }
        }

        for name in single_files {
            let url = directory.join(&name);
            let Some(&size) = files.get(&name) else {
                continue;
            };
            if !has_gguf_magic(&url) {
                continue;
            }
            let base = &name[..name.len() - ".gguf".len()];
            let quant = quantization_in_gguf_name(base);
            let meta = read_gguf_general_metadata(&url);
            models.push(LocalModel::new(
                gguf_display_name(meta.as_ref(), base),
                ModelFormat::Gguf,
                url,
                size,
                root_path.to_path_buf(),
                quant,
            ));
        }

        for (key, parts) in split_groups {
            if parts.len() != key.total {
                continue;
            }
            let Some(first) = parts.get(&1) else {
                continue;
            };
            let url = directory.join(first);
            if !has_gguf_magic(&url) {
                continue;
            }
            let total_size: u64 = parts
                .values()
                .map(|fname| files.get(fname).copied().unwrap_or(0))
                .sum();
            let quant = quantization_in_gguf_name(&key.prefix);
            let meta = read_gguf_general_metadata(&url);
            models.push(LocalModel::new(
                gguf_display_name(meta.as_ref(), &key.prefix),
                ModelFormat::Gguf,
                url,
                total_size,
                root_path.to_path_buf(),
                quant,
            ));
        }
    }

    models
}

fn split_info(name: &str) -> Option<(SplitGroupKey, usize)> {
    static SPLIT_RE: OnceLock<Regex> = OnceLock::new();
    let re = SPLIT_RE.get_or_init(|| Regex::new(r"(?i)^(.+)-(\d{5})-of-(\d{5})\.gguf$").unwrap());
    let caps = re.captures(name)?;
    let prefix = caps.get(1)?.as_str().to_string();
    let part: usize = caps.get(2)?.as_str().parse().ok()?;
    let total: usize = caps.get(3)?.as_str().parse().ok()?;
    if total > 1 && part >= 1 && part <= total {
        Some((SplitGroupKey { prefix, total }, part))
    } else {
        None
    }
}

fn is_projector(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("mmproj") || lower.contains("projector")
}

pub fn has_gguf_magic(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 8];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    if &header[0..4] != b"GGUF" {
        return false;
    }
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    (1..=16).contains(&version)
}

pub fn quantization_in_gguf_name(name: &str) -> Option<String> {
    static QUANT_RE: OnceLock<Regex> = OnceLock::new();
    let re = QUANT_RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[-_.])((?:IQ\d+_[A-Z0-9_]+)|(?:Q\d+_K(?:_[A-Z]+)?)|(?:Q\d+_\d+)|(?:MXFP4(?:_MOE)?)|(?:BF16|F16|F32))(?:$|[-_.])",
        )
        .unwrap()
    });
    re.captures_iter(name)
        .last()
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;

    fn write_dummy_gguf(path: &Path) {
        let mut f = File::create(path).unwrap();
        f.write_all(b"GGUF").unwrap();
        f.write_all(&3u32.to_le_bytes()).unwrap();
        f.write_all(&0u64.to_le_bytes()).unwrap();
        f.write_all(&0u64.to_le_bytes()).unwrap();
    }

    #[test]
    fn scans_single_and_split_gguf_and_ignores_projector() {
        let dir = tempdir().unwrap();
        write_dummy_gguf(&dir.path().join("Qwen3-8B-Q4_K_M.gguf"));
        write_dummy_gguf(&dir.path().join("mmproj-model-f16.gguf"));
        write_dummy_gguf(&dir.path().join("Llama-3-70B-Q4_K_M-00001-of-00002.gguf"));
        write_dummy_gguf(&dir.path().join("Llama-3-70B-Q4_K_M-00002-of-00002.gguf"));
        // Incomplete split should be ignored
        write_dummy_gguf(&dir.path().join("Broken-00001-of-00003.gguf"));
        // Invalid header should be ignored
        fs::write(dir.path().join("not-a-model.gguf"), b"NOPE12345678").unwrap();

        let models = scan_roots(&[dir.path().to_path_buf()]);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].display_name(), "Llama 3 70B · Q4_K_M");
        assert_eq!(models[1].display_name(), "Qwen3 8B · Q4_K_M");
    }
}
