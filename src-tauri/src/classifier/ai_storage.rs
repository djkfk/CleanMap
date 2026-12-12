use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

use crate::models::{AiAdviceLevel, AiConfigView, SaveAiConfigInput};

pub const DEFAULT_AI_TIMEOUT_SECS: u32 = 25;
pub const MIN_AI_TIMEOUT_SECS: u32 = 5;
pub const MAX_AI_TIMEOUT_SECS: u32 = 120;
pub const MAX_AI_CACHE_ENTRIES: usize = 500;

const CONFIG_FILE_NAME: &str = "ai_config.json";
const CACHE_FILE_NAME: &str = "ai_cache.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredAiConfig {
    pub enabled: bool,
    pub provider_preset: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub encrypted_api_key_hex: Option<String>,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u32,
}

fn default_timeout_secs() -> u32 {
    DEFAULT_AI_TIMEOUT_SECS
}

impl Default for StoredAiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            provider_preset: "deepseek".to_string(),
            base_url: "https://api.deepseek.com/v1".to_string(),
            model: "deepseek-chat".to_string(),
            encrypted_api_key_hex: None,
            timeout_secs: DEFAULT_AI_TIMEOUT_SECS,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CachedAiAdvice {
    pub display_name: String,
    pub vendor: Option<String>,
    pub advice_level: AiAdviceLevel,
    pub what_is_it: String,
    pub impact_of_delete: String,
    pub model: String,
    pub updated_at_utc: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiAdviceCache {
    pub entries: HashMap<String, CachedAiAdvice>,
}

pub fn default_ai_storage_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("ClearMap"))
        .unwrap_or_else(|_| std::env::temp_dir().join("ClearMap"))
}

pub fn normalize_cache_key(masked_rel_path: &str) -> String {
    masked_rel_path
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_to_bytes(hex_str: &str) -> Option<Vec<u8>> {
    let s = hex_str.trim();
    if s.is_empty() || s.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let raw = s.as_bytes();
    for pair in raw.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

pub fn dpapi_encrypt_hex(plain: &str) -> Result<String, String> {
    let mut in_bytes = plain.as_bytes().to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_bytes.len() as u32,
        pbData: in_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("Windows DPAPI 密钥加密失败: {e}"))?;
        let encoded = if out_blob.pbData.is_null() {
            String::new()
        } else {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let s = bytes_to_hex(slice);
            let _ = LocalFree(HLOCAL(out_blob.pbData as *mut c_void));
            s
        };
        Ok(encoded)
    }
}

pub fn dpapi_decrypt_hex(hex_str: &str) -> Option<String> {
    let mut cipher_bytes = hex_to_bytes(hex_str)?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: cipher_bytes.len() as u32,
        pbData: cipher_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .is_err()
        {
            return None;
        }
        let result = if out_blob.pbData.is_null() {
            Some(String::new())
        } else {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let s = String::from_utf8(slice.to_vec()).ok();
            let _ = LocalFree(HLOCAL(out_blob.pbData as *mut c_void));
            s
        };
        result
    }
}

pub fn mask_api_key(plain: &str) -> String {
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() < 8 {
        return "****".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    if trimmed.starts_with("sk-") {
        format!("sk-****{tail}")
    } else {
        let head: String = chars[..2].iter().collect();
        format!("{head}****{tail}")
    }
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建配置目录: {e}"))?;
    }
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    let tmp_path = path.with_extension("json.tmp");
    std::fs::write(&tmp_path, json.as_bytes()).map_err(|e| format!("写入临时配置文件失败: {e}"))?;
    if std::fs::rename(&tmp_path, path).is_err() {
        std::fs::write(path, json.as_bytes()).map_err(|e| format!("保存配置文件失败: {e}"))?;
        let _ = std::fs::remove_file(&tmp_path);
    }
    Ok(())
}

pub fn load_ai_config(dir: &Path) -> StoredAiConfig {
    let path = dir.join(CONFIG_FILE_NAME);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return StoredAiConfig::default();
    };
    let mut cfg = serde_json::from_str::<StoredAiConfig>(&raw).unwrap_or_default();
    cfg.timeout_secs = cfg
        .timeout_secs
        .clamp(MIN_AI_TIMEOUT_SECS, MAX_AI_TIMEOUT_SECS);
    cfg
}

pub fn save_ai_config_with_input(
    dir: &Path,
    existing: &StoredAiConfig,
    input: &SaveAiConfigInput,
) -> Result<StoredAiConfig, String> {
    let base_url = input.base_url.trim().to_string();
    let model = input.model.trim().to_string();
    let provider_preset = if input.provider_preset.trim().is_empty() {
        "custom".to_string()
    } else {
        input.provider_preset.trim().to_ascii_lowercase()
    };

    if !base_url.is_empty() {
        crate::classifier::winhttp_client::parse_endpoint(&base_url)
            .map_err(|e| e.to_string())?;
    }

    let same_host = extract_url_host(&existing.base_url)
        .zip(extract_url_host(&base_url))
        .map(|(a, b)| a.eq_ignore_ascii_case(&b))
        .unwrap_or(false);

    let encrypted_api_key_hex = match input.api_key.as_deref() {
        None => {
            if provider_preset == "ollama" || !same_host {
                None
            } else {
                existing.encrypted_api_key_hex.clone()
            }
        }
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.chars().any(char::is_control) {
                return Err("API Key 包含非法控制字符或换行符".to_string());
            }
            if trimmed.is_empty() {
                None
            } else {
                Some(dpapi_encrypt_hex(trimmed)?)
            }
        }
    };

    let timeout_secs = input
        .timeout_secs
        .unwrap_or(existing.timeout_secs)
        .clamp(MIN_AI_TIMEOUT_SECS, MAX_AI_TIMEOUT_SECS);

    let next = StoredAiConfig {
        enabled: input.enabled,
        provider_preset,
        base_url,
        model,
        encrypted_api_key_hex,
        timeout_secs,
    };

    atomic_write_json(&dir.join(CONFIG_FILE_NAME), &next)?;
    Ok(next)
}

fn extract_url_host(url: &str) -> Option<String> {
    crate::classifier::winhttp_client::parse_endpoint(url)
        .ok()
        .map(|ep| ep.host)
}

pub fn resolve_effective_api_key_for_target(
    stored: &StoredAiConfig,
    target_preset: &str,
    target_base_url: &str,
    override_input: Option<&str>,
) -> Option<String> {
    if let Some(raw) = override_input {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return None;
        }
        return Some(trimmed.to_string());
    }

    if target_preset.trim().eq_ignore_ascii_case("ollama") {
        return None;
    }

    let stored_host = extract_url_host(&stored.base_url)?;
    let target_host = extract_url_host(target_base_url)?;
    if !stored_host.eq_ignore_ascii_case(&target_host) {
        return None;
    }

    resolve_effective_api_key(stored, None)
}

pub fn resolve_effective_api_key(
    stored: &StoredAiConfig,
    override_input: Option<&str>,
) -> Option<String> {
    match override_input {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => stored
            .encrypted_api_key_hex
            .as_deref()
            .and_then(dpapi_decrypt_hex)
            .filter(|s| !s.trim().is_empty()),
    }
}

pub fn to_config_view(cfg: &StoredAiConfig) -> AiConfigView {
    let decrypted = cfg
        .encrypted_api_key_hex
        .as_deref()
        .and_then(dpapi_decrypt_hex)
        .filter(|s| !s.trim().is_empty());
    let has_api_key = decrypted.is_some();
    let masked_api_key = decrypted.as_deref().map(mask_api_key).unwrap_or_default();
    let allows_no_key = matches!(cfg.provider_preset.as_str(), "ollama" | "custom");
    let is_configured = !cfg.base_url.trim().is_empty()
        && !cfg.model.trim().is_empty()
        && (allows_no_key || has_api_key);

    AiConfigView {
        enabled: cfg.enabled,
        is_configured,
        provider_preset: cfg.provider_preset.clone(),
        base_url: cfg.base_url.clone(),
        model: cfg.model.clone(),
        has_api_key,
        masked_api_key,
        timeout_secs: cfg.timeout_secs,
    }
}

pub fn load_ai_cache(dir: &Path) -> AiAdviceCache {
    let path = dir.join(CACHE_FILE_NAME);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return AiAdviceCache::default();
    };
    serde_json::from_str::<AiAdviceCache>(&raw).unwrap_or_default()
}

pub fn save_ai_cache(dir: &Path, cache: &mut AiAdviceCache) -> Result<(), String> {
    if cache.entries.len() > MAX_AI_CACHE_ENTRIES {
        let mut keys_by_age: Vec<(String, i64)> = cache
            .entries
            .iter()
            .map(|(k, v)| (k.clone(), v.updated_at_utc))
            .collect();
        keys_by_age.sort_by_key(|(_, ts)| *ts);
        let remove_count = cache.entries.len() - MAX_AI_CACHE_ENTRIES;
        for (k, _) in keys_by_age.into_iter().take(remove_count) {
            cache.entries.remove(&k);
        }
    }
    atomic_write_json(&dir.join(CACHE_FILE_NAME), cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "clearmap_ai_storage_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_dpapi_roundtrip_and_corrupted_hex_graceful_fallback() {
        let secret = "sk-test-密钥-ClearMap-9876543210";
        let cipher_hex = dpapi_encrypt_hex(secret).expect("dpapi encrypt");
        assert_ne!(cipher_hex, secret);
        assert!(!cipher_hex.is_empty());

        let plain = dpapi_decrypt_hex(&cipher_hex).expect("dpapi decrypt");
        assert_eq!(plain, secret);

        assert_eq!(dpapi_decrypt_hex("not-valid-hex!!"), None);
        assert_eq!(dpapi_decrypt_hex("deadbeefcafebabe"), None);
    }

    #[test]
    fn test_mask_api_key_variants() {
        assert_eq!(mask_api_key(""), "");
        assert_eq!(mask_api_key("123456"), "****");
        assert_eq!(mask_api_key("sk-1234567890abcd"), "sk-****abcd");
    }

    #[test]
    fn test_save_config_key_three_states_and_ollama_ready() {
        let dir = temp_test_dir("three_states");
        let initial = load_ai_config(&dir);
        assert!(initial.enabled);
        let initial_view = to_config_view(&initial);
        assert!(!initial_view.is_configured);
        assert!(!initial_view.has_api_key);

        // 1. 写入新 Key
        let saved = save_ai_config_with_input(
            &dir,
            &initial,
            &SaveAiConfigInput {
                enabled: true,
                provider_preset: "deepseek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                model: "deepseek-chat".to_string(),
                api_key: Some("sk-abc123456789".to_string()),
                timeout_secs: Some(30),
            },
        )
        .expect("save key");
        let view1 = to_config_view(&saved);
        assert!(view1.is_configured);
        assert!(view1.has_api_key);
        assert_eq!(view1.masked_api_key, "sk-****6789");

        // 2. api_key: None 保持原 Key 不变
        let kept = save_ai_config_with_input(
            &dir,
            &saved,
            &SaveAiConfigInput {
                enabled: false,
                provider_preset: "deepseek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                model: "deepseek-reasoner".to_string(),
                api_key: None,
                timeout_secs: Some(25),
            },
        )
        .expect("keep key");
        assert!(!kept.enabled);
        assert_eq!(
            resolve_effective_api_key(&kept, None).as_deref(),
            Some("sk-abc123456789")
        );

        // 3. api_key: Some("") 清空原 Key
        let cleared = save_ai_config_with_input(
            &dir,
            &kept,
            &SaveAiConfigInput {
                enabled: true,
                provider_preset: "deepseek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                model: "deepseek-chat".to_string(),
                api_key: Some(String::new()),
                timeout_secs: None,
            },
        )
        .expect("clear key");
        let view_cleared = to_config_view(&cleared);
        assert!(!view_cleared.has_api_key);
        assert!(!view_cleared.is_configured);

        // 4. Ollama 免 Key 即视为已配置
        let ollama = save_ai_config_with_input(
            &dir,
            &cleared,
            &SaveAiConfigInput {
                enabled: true,
                provider_preset: "ollama".to_string(),
                base_url: "http://127.0.0.1:11434/v1".to_string(),
                model: "qwen2.5:7b".to_string(),
                api_key: None,
                timeout_secs: None,
            },
        )
        .expect("save ollama");
        let view_ollama = to_config_view(&ollama);
        assert!(view_ollama.is_configured);
        assert!(!view_ollama.has_api_key);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_ai_cache_evicts_oldest_over_500_and_resets_corrupted_json() {
        let dir = temp_test_dir("cache_evict");
        let mut cache = AiAdviceCache::default();
        for i in 0..505i64 {
            let key = normalize_cache_key(&format!("%LOCALAPPDATA%\\Vendor\\Dir_{i}\\"));
            cache.entries.insert(
                key,
                CachedAiAdvice {
                    display_name: format!("目录 {i}"),
                    vendor: None,
                    advice_level: AiAdviceLevel::SafeCache,
                    what_is_it: "缓存".to_string(),
                    impact_of_delete: "可重建".to_string(),
                    model: "deepseek-chat".to_string(),
                    updated_at_utc: 1_700_000_000 + i,
                },
            );
        }
        save_ai_cache(&dir, &mut cache).expect("save cache");
        assert_eq!(cache.entries.len(), MAX_AI_CACHE_ENTRIES);
        assert!(!cache.entries.contains_key("%localappdata%/vendor/dir_0"));
        assert!(cache.entries.contains_key("%localappdata%/vendor/dir_504"));

        let reloaded = load_ai_cache(&dir);
        assert_eq!(reloaded.entries.len(), MAX_AI_CACHE_ENTRIES);

        std::fs::write(dir.join("ai_cache.json"), "{broken json!!!").unwrap();
        let recovered = load_ai_cache(&dir);
        assert!(recovered.entries.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_key_blocks_ollama_and_cross_host_key_leak() {
        let dir = temp_test_dir("cross_host_key");
        let initial = load_ai_config(&dir);
        let saved = save_ai_config_with_input(
            &dir,
            &initial,
            &SaveAiConfigInput {
                enabled: true,
                provider_preset: "deepseek".to_string(),
                base_url: "https://api.deepseek.com/v1".to_string(),
                model: "deepseek-chat".to_string(),
                api_key: Some("sk-secret-cloud-key-9999".to_string()),
                timeout_secs: Some(25),
            },
        )
        .expect("save deepseek");

        // 同主机 + 非 ollama 允许复用已存密钥
        assert_eq!(
            resolve_effective_api_key_for_target(
                &saved,
                "deepseek",
                "https://api.deepseek.com/v1",
                None
            )
            .as_deref(),
            Some("sk-secret-cloud-key-9999")
        );
        // 切到 ollama 绝不发送已存云端密钥
        assert_eq!(
            resolve_effective_api_key_for_target(
                &saved,
                "ollama",
                "http://127.0.0.1:11434/v1",
                None
            ),
            None
        );
        // 切到不同主机的自定义地址且未显式填新 Key，绝不泄露旧云端 Key
        assert_eq!(
            resolve_effective_api_key_for_target(
                &saved,
                "custom",
                "http://other-host.local/v1",
                None
            ),
            None
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
