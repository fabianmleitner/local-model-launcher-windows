use regex::Regex;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GgufGeneralMetadata {
    pub name: Option<String>,
    pub basename: Option<String>,
    pub size_label: Option<String>,
    pub finetune: Option<String>,
}

impl GgufGeneralMetadata {
    pub fn suggested_name(&self) -> Option<String> {
        if let Some(name) = &self.name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        let parts: Vec<&str> = [&self.basename, &self.size_label, &self.finetune]
            .into_iter()
            .filter_map(|v| v.as_deref().map(str::trim))
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("-"))
        }
    }
}

/// Reads the `general.*` keys of a GGUF header (up to 4 MB).
pub fn read_gguf_general_metadata(path: &Path) -> Option<GgufGeneralMetadata> {
    let file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.take(4 * 1024 * 1024).read_to_end(&mut buf).ok()?;
    if buf.len() < 24 {
        return None;
    }

    let mut parser = Parser { data: &buf, offset: 0 };
    if parser.read_bytes(4)? != b"GGUF" {
        return None;
    }
    let version = parser.read_u32()?;
    if !(2..=16).contains(&version) {
        return None;
    }
    parser.skip(8)?; // tensor count
    let kv_count = parser.read_u64()?;

    let mut meta = GgufGeneralMetadata::default();
    let mut saw_general = false;

    for _ in 0..kv_count.min(100_000) {
        let Some(key) = parser.read_string() else {
            break;
        };
        let Some(value_type) = parser.read_u32() else {
            break;
        };

        if !key.starts_with("general.") {
            if saw_general {
                break;
            }
            if !parser.skip_value(value_type, 0) {
                break;
            }
            continue;
        }
        saw_general = true;

        if value_type == 8 {
            if let Some(val) = parser.read_string() {
                match key.as_str() {
                    "general.name" => meta.name = Some(val),
                    "general.basename" => meta.basename = Some(val),
                    "general.size_label" => meta.size_label = Some(val),
                    "general.finetune" => meta.finetune = Some(val),
                    _ => {}
                }
            } else {
                break;
            }
        } else if !parser.skip_value(value_type, 0) {
            break;
        }
    }

    if meta.suggested_name().is_some() {
        Some(meta)
    } else {
        None
    }
}

struct Parser<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Parser<'a> {
    fn read_bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count)?;
        if end > self.data.len() {
            return None;
        }
        let slice = &self.data[self.offset..end];
        self.offset = end;
        Some(slice)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        let end = self.offset.checked_add(count)?;
        if end > self.data.len() {
            return None;
        }
        self.offset = end;
        Some(())
    }

    fn read_u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.read_bytes(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    fn read_u64(&mut self) -> Option<u64> {
        let bytes: [u8; 8] = self.read_bytes(8)?.try_into().ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    fn read_string(&mut self) -> Option<String> {
        let len = usize::try_from(self.read_u64()?).ok()?;
        if len > self.data.len().saturating_sub(self.offset) {
            return None;
        }
        let bytes = self.read_bytes(len)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    fn skip_value(&mut self, value_type: u32, depth: u8) -> bool {
        if depth >= 8 {
            return false;
        }
        match value_type {
            0 | 1 | 7 => self.skip(1).is_some(),
            2 | 3 => self.skip(2).is_some(),
            4 | 5 | 6 => self.skip(4).is_some(),
            10 | 11 | 12 => self.skip(8).is_some(),
            8 => {
                let Some(len) = self.read_u64().and_then(|n| usize::try_from(n).ok()) else {
                    return false;
                };
                self.skip(len).is_some()
            }
            9 => {
                let (Some(elem_type), Some(count)) = (self.read_u32(), self.read_u64()) else {
                    return false;
                };
                for _ in 0..count {
                    if !self.skip_value(elem_type, depth + 1) {
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }
}

const FAMILIES: &[(&str, &str)] = &[
    ("paligemma", "PaliGemma"),
    ("codegemma", "CodeGemma"),
    ("gemma", "Gemma"),
    ("qwen", "Qwen"),
    ("codellama", "CodeLlama"),
    ("llama", "Llama"),
    ("pixtral", "Pixtral"),
    ("mistral", "Mistral"),
    ("mixtral", "Mixtral"),
    ("deepseek", "DeepSeek"),
    ("smollm", "SmolLM"),
    ("internlm", "InternLM"),
    ("starcoder", "StarCoder"),
    ("nemotron", "Nemotron"),
    ("minimax", "MiniMax"),
    ("granite", "Granite"),
    ("falcon", "Falcon"),
    ("olmo", "OLMo"),
    ("phi", "Phi"),
    ("glm", "GLM"),
    ("lfm", "LFM"),
    ("kimi", "Kimi"),
    ("gpt", "GPT"),
    ("ernie", "Ernie"),
];

fn map_token_word(lower: &str) -> Option<&'static str> {
    match lower {
        "it" | "instruct" => Some("Instruct"),
        "chat" => Some("Chat"),
        "base" => Some("Base"),
        "coder" => Some("Coder"),
        "fast" => Some("Fast"),
        "thinking" => Some("Thinking"),
        "reasoning" => Some("Reasoning"),
        "abliterated" => Some("Abliterated"),
        "vision" => Some("Vision"),
        "audio" => Some("Audio"),
        "moe" => Some("MoE"),
        "mini" => Some("Mini"),
        "nano" => Some("Nano"),
        "pro" => Some("Pro"),
        "max" => Some("Max"),
        "flash" => Some("Flash"),
        "turbo" => Some("Turbo"),
        "distill" | "distilled" => Some("Distill"),
        "qvq" => Some("QVQ"),
        _ => None,
    }
}

pub fn gguf_display_name(metadata: Option<&GgufGeneralMetadata>, file_base: &str) -> String {
    if let Some(suggested) = metadata.and_then(GgufGeneralMetadata::suggested_name) {
        if let Some(readable) = humanize(&suggested) {
            return readable;
        }
    }
    humanize(file_base).unwrap_or_else(|| file_base.to_string())
}

pub fn humanize(raw: &str) -> Option<String> {
    static MARKER_REGEXES: OnceLock<Vec<Regex>> = OnceLock::new();
    static TOKEN_REGEX: OnceLock<Regex> = OnceLock::new();

    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return None;
    }

    // Drop an organization prefix such as "unsloth/".
    if let Some(idx) = text.rfind('/') {
        if !text[..idx].chars().any(char::is_whitespace) {
            text = text[idx + 1..].to_string();
        }
    }

    let markers = MARKER_REGEXES.get_or_init(|| {
        [
            r"(?i)(?:^|[^A-Za-z0-9])UD-",
            r"(?i)(?:^|[^A-Za-z0-9])IQ\d+_[A-Za-z0-9_]+(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])Q\d+_K(?:_[A-Za-z0-9]+)?(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])Q\d+_\d+(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])MXFP4(?:_MOE)?(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])(?:BF16|FP16|F16|F32|FP8|INT4|INT8|W4A16|W8A16)(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])\d+BIT(?:$|[^A-Za-z0-9])",
            r"(?i)(?:^|[^A-Za-z0-9])(?:MLX|GGUF|GGML|SAFETENSORS)(?:$|[^A-Za-z0-9])",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });

    for re in markers {
        text = re.replace_all(&text, " ").into_owned();
    }

    let token_re = TOKEN_REGEX
        .get_or_init(|| Regex::new(r"[\p{L}\p{N}]+(?:\.[\p{L}\p{N}]+)*").unwrap());

    let tokens: Vec<String> = token_re
        .find_iter(&text)
        .filter_map(|m| format_token(m.as_str()))
        .collect();

    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn format_token(token: &str) -> Option<String> {
    static PARAM_RE: OnceLock<Regex> = OnceLock::new();
    static VERSION_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    static CTX_RE: OnceLock<Regex> = OnceLock::new();

    let lower = token.to_lowercase();
    if matches!(
        lower.as_str(),
        "mlx" | "gguf" | "ggml" | "safetensors" | "fp16" | "bf16"
    ) {
        return None;
    }
    if let Some(mapped) = map_token_word(&lower) {
        return Some(mapped.to_string());
    }

    let param_re = PARAM_RE.get_or_init(|| Regex::new(r"^(?:[ae])?\d+(?:\.\d+)?b$").unwrap());
    if param_re.is_match(&lower) {
        return Some(lower.to_uppercase());
    }

    let version_re = VERSION_RE.get_or_init(|| Regex::new(r"^v\d+(?:\.\d+)?$").unwrap());
    if version_re.is_match(&lower) {
        return Some(format!("v{}", &lower[1..]));
    }

    let num_re = NUM_RE.get_or_init(|| Regex::new(r"^\d+(?:\.\d+)?$").unwrap());
    if num_re.is_match(&lower) {
        return Some(lower);
    }

    let ctx_re = CTX_RE.get_or_init(|| Regex::new(r"^\d+k$").unwrap());
    if ctx_re.is_match(&lower) {
        return Some(lower.to_uppercase());
    }

    for &(prefix, family_name) in FAMILIES {
        if let Some(suffix) = lower.strip_prefix(prefix) {
            if suffix.is_empty()
                || suffix
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || c == '.')
            {
                return Some(format!("{family_name}{suffix}"));
            }
        }
    }

    if token.chars().any(char::is_uppercase) {
        return Some(token.to_string());
    }

    let mut chars = token.chars();
    let first = chars.next()?;
    Some(format!("{}{}", first.to_uppercase(), chars.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humanizes_common_model_names() {
        assert_eq!(
            humanize("Qwen3-0.6B-Q4_K_M").as_deref(),
            Some("Qwen3 0.6B")
        );
        assert_eq!(
            humanize("gemma-3-1b-it-Q4_K_M").as_deref(),
            Some("Gemma 3 1B Instruct")
        );
        assert_eq!(
            humanize("unsloth/DeepSeek-R1-Distill-Qwen-14B-UD-Q4_K_XL").as_deref(),
            Some("DeepSeek R1 Distill Qwen 14B")
        );
    }
}
