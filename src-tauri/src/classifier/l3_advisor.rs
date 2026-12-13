use std::fmt;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::classifier::winhttp_client::{normalize_chat_completions_url, post_json};
use crate::cleaner::guard::assert_not_hardcoded_forbidden;
use crate::models::{
    AiAdviceLevel, AiConnectionTestResult, NodeKind, RiskLevel, SemanticInfo, SemanticSource,
    YellowAction,
};
use crate::store::{NodeId, TreeStore};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedDirFeatures {
    pub masked_rel_path: String,
    pub total_size_bytes: u64,
    pub file_count: u64,
    pub child_dir_names: Vec<String>,
    pub top_extensions: Vec<(String, f32)>,
    pub pe_company: Option<String>,
    pub pe_product: Option<String>,
    pub days_since_modified: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiAdviceResult {
    pub display_name: String,
    pub vendor: Option<String>,
    pub advice_level: AiAdviceLevel,
    pub what_is_it: String,
    pub impact_of_delete: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvisorError {
    NotEnabledInV1,
    NetworkDisabled,
    InvalidConfig(String),
    Http(String),
    InvalidResponse(String),
}

impl fmt::Display for AdvisorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdvisorError::NotEnabledInV1 => write!(f, "当前未启用 AI 目录顾问"),
            AdvisorError::NetworkDisabled => write!(f, "离线模式下禁止发起网络请求"),
            AdvisorError::InvalidConfig(msg) => write!(f, "AI 配置不完整：{msg}"),
            AdvisorError::Http(msg) => write!(f, "{msg}"),
            AdvisorError::InvalidResponse(msg) => write!(f, "解析大模型返回内容失败：{msg}"),
        }
    }
}

pub trait AiDirectoryAdvisor: Send + Sync {
    fn analyze(&self, features: SanitizedDirFeatures) -> Result<AiAdviceResult, AdvisorError>;
}

pub struct NoopAiAdvisor;

impl AiDirectoryAdvisor for NoopAiAdvisor {
    fn analyze(&self, _features: SanitizedDirFeatures) -> Result<AiAdviceResult, AdvisorError> {
        Err(AdvisorError::NotEnabledInV1)
    }
}

pub struct OpenAiCompatibleAdvisor {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_secs: u32,
}

impl OpenAiCompatibleAdvisor {
    pub fn new(
        base_url: String,
        model: String,
        api_key: Option<String>,
        timeout_secs: u32,
    ) -> Self {
        Self {
            base_url,
            model,
            api_key,
            timeout_secs,
        }
    }
}

const SYSTEM_PROMPT: &str = r#"你是 Windows 磁盘空间分析与安全清理专家。用户会提供某个未知文件夹的【脱敏结构元数据】（不包含任何文件内容与用户名）。
请根据路径模式、子目录名称、文件扩展名占比、文件体量与厂商签名，用通俗直白的简体中文向普通电脑用户解释该文件夹的作用和删除影响。
规则：
1. 必须仅输出一个合法的 JSON 对象，不要附加任何解释或 Markdown 标记。
2. 字段格式严格如下：
{"displayName":"15字以内简短中文名称","vendor":"推测所属软件或厂商名，不确定填null","adviceLevel":"safeCache|cautionData|coreSystem|unknown","whatIsIt":"30到80字，通俗解释它是干什么的","impactOfDelete":"30到80字，通俗解释删了会怎样以及建议怎么处理"}
3. adviceLevel 定义：
- safeCache：明确属于临时缓存、渲染/着色器缓存、日志、安装包缓存或可自动重建的冗余文件；
- cautionData：可能包含用户文档、配置、聊天记录、账号数据、项目工程或游戏存档；
- coreSystem：属于软件主程序运行组件、运行库、驱动或系统关键文件；
- unknown：特征不足无法可靠判断，宁可保守不要臆断。"#;

impl AiDirectoryAdvisor for OpenAiCompatibleAdvisor {
    fn analyze(&self, features: SanitizedDirFeatures) -> Result<AiAdviceResult, AdvisorError> {
        if self.base_url.trim().is_empty() || self.model.trim().is_empty() {
            return Err(AdvisorError::InvalidConfig(
                "请先填写大模型接口地址 (Base URL) 与模型名称 (Model)".to_string(),
            ));
        }
        let endpoint = normalize_chat_completions_url(&self.base_url)
            .map_err(|e| AdvisorError::Http(e.to_string()))?;
        let feature_json = serde_json::to_string_pretty(&features)
            .map_err(|e| AdvisorError::InvalidConfig(format!("特征序列化失败: {e}")))?;

        let user_prompt = format!(
            "请分析以下 Windows 脱敏文件夹特征并返回严格 JSON：\n{feature_json}"
        );

        let payload = json!({
            "model": self.model.trim(),
            "temperature": 0.2,
            "max_tokens": 2048,
            "messages": [
                { "role": "system", "content": SYSTEM_PROMPT },
                { "role": "user", "content": user_prompt }
            ]
        });

        let raw_body = post_json(
            &endpoint,
            self.api_key.as_deref(),
            &payload.to_string(),
            self.timeout_secs,
        )
        .map_err(|e| AdvisorError::Http(e.to_string()))?;

        parse_ai_advice_from_chat_response(&raw_body)
    }
}

pub fn test_openai_connection(
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
    timeout_secs: u32,
) -> Result<AiConnectionTestResult, AdvisorError> {
    if base_url.trim().is_empty() || model.trim().is_empty() {
        return Err(AdvisorError::InvalidConfig(
            "接口地址与模型名称不能为空".to_string(),
        ));
    }
    let endpoint = normalize_chat_completions_url(base_url)
        .map_err(|e| AdvisorError::Http(e.to_string()))?;
    let payload = json!({
        "model": model.trim(),
        "temperature": 0.0,
        "max_tokens": 64,
        "messages": [
            { "role": "user", "content": "请仅回复 OK" }
        ]
    });

    let start = Instant::now();
    let raw_body = post_json(&endpoint, api_key, &payload.to_string(), timeout_secs)
        .map_err(|e| AdvisorError::Http(e.to_string()))?;
    let latency_ms = start.elapsed().as_millis() as u64;

    let parsed: Value = serde_json::from_str(&raw_body)
        .map_err(|e| AdvisorError::InvalidResponse(format!("服务端未返回合法 JSON: {e}")))?;
    let content = extract_message_content(&parsed)
        .ok_or_else(|| AdvisorError::InvalidResponse("响应中缺少 choices[0].message.content".to_string()))?;
    let clean = strip_think_blocks(&content);
    let model_echo: String = clean.trim().chars().take(60).collect();

    Ok(AiConnectionTestResult {
        latency_ms,
        model_echo: if model_echo.is_empty() {
            "连接成功".to_string()
        } else {
            model_echo
        },
    })
}

fn extract_message_content(root: &Value) -> Option<String> {
    let message = root.get("choices")?.as_array()?.first()?.get("message")?;
    if let Some(s) = message.get("content").and_then(|v| v.as_str()) {
        if !s.trim().is_empty() {
            return Some(s.to_string());
        }
    }
    if let Some(parts) = message.get("content").and_then(|v| v.as_array()) {
        let joined: String = parts
            .iter()
            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.trim().is_empty() {
            return Some(joined);
        }
    }
    None
}

fn strip_think_blocks(input: &str) -> String {
    let mut s = input.to_string();
    loop {
        let lower = s.to_ascii_lowercase();
        let Some(start) = lower.find("<think>") else {
            break;
        };
        if let Some(end_rel) = lower[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            s.replace_range(start..end, "");
        } else {
            s.truncate(start);
            break;
        }
    }
    let lower_after = s.to_ascii_lowercase();
    if let Some(close_idx) = lower_after.rfind("</think>") {
        s = s[close_idx + "</think>".len()..].to_string();
    }
    s
}

fn extract_all_json_objects(input: &str) -> Vec<&str> {
    let bytes = input.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;

    while pos < bytes.len() {
        let Some(rel_start) = input[pos..].find('{') else {
            break;
        };
        let start = pos + rel_start;
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut found_end = None;

        for (rel_idx, &b) in bytes[start..].iter().enumerate() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_string = false;
                }
                continue;
            }
            match b {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    if depth == 0 {
                        found_end = Some(start + rel_idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }

        if let Some(end) = found_end {
            out.push(&input[start..end]);
            pos = end;
        } else {
            pos = start + 1;
        }
    }
    out
}

fn escape_raw_newlines_in_json_strings(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    for ch in input.chars() {
        if in_string {
            if escaped {
                escaped = false;
                out.push(ch);
            } else if ch == '\\' {
                escaped = true;
                out.push(ch);
            } else if ch == '"' {
                in_string = false;
                out.push(ch);
            } else if ch == '\n' {
                out.push_str("\\n");
            } else if ch == '\r' {
                // drop raw CR inside JSON string
            } else {
                out.push(ch);
            }
        } else {
            if ch == '"' {
                in_string = true;
            }
            out.push(ch);
        }
    }
    out
}

fn deserialize_null_as_empty<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

fn extract_json_string_field_loose(input: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let key_idx = input.find(&needle)?;
    let rest = &input[key_idx + needle.len()..];
    let colon_idx = rest.find(':')?;
    let after_colon = rest[colon_idx + 1..].trim_start();
    if after_colon.starts_with("null") {
        return None;
    }
    if !after_colon.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for ch in after_colon[1..].chars() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                't' => out.push(' '),
                'r' => {}
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            break;
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn salvage_truncated_json(input: &str) -> Option<RawLlmAdvice> {
    if !input.contains('{') {
        return None;
    }
    let display_name = extract_json_string_field_loose(input, "displayName").unwrap_or_default();
    let vendor = extract_json_string_field_loose(input, "vendor");
    let advice_level = extract_json_string_field_loose(input, "adviceLevel");
    let what_is_it = extract_json_string_field_loose(input, "whatIsIt").unwrap_or_default();
    let impact_of_delete =
        extract_json_string_field_loose(input, "impactOfDelete").unwrap_or_default();

    if display_name.is_empty() && what_is_it.is_empty() && impact_of_delete.is_empty() {
        return None;
    }

    Some(RawLlmAdvice {
        display_name,
        vendor,
        advice_level,
        what_is_it,
        impact_of_delete,
    })
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLlmAdvice {
    #[serde(default, deserialize_with = "deserialize_null_as_empty")]
    display_name: String,
    #[serde(default)]
    vendor: Option<String>,
    #[serde(default)]
    advice_level: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_as_empty")]
    what_is_it: String,
    #[serde(default, deserialize_with = "deserialize_null_as_empty")]
    impact_of_delete: String,
}

fn build_advice_from_raw(raw: RawLlmAdvice) -> AiAdviceResult {
    let advice_level = match raw
        .advice_level
        .as_deref()
        .unwrap_or("unknown")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "safecache" | "safe_cache" | "cache" => AiAdviceLevel::SafeCache,
        "cautiondata" | "caution_data" | "caution" | "userdata" => AiAdviceLevel::CautionData,
        "coresystem" | "core_system" | "core" | "system" | "red" => AiAdviceLevel::CoreSystem,
        _ => AiAdviceLevel::Unknown,
    };

    let vendor = raw
        .vendor
        .map(|v| truncate_chars(&v, 40))
        .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("null") && v != "未知");

    let what_is_it = truncate_chars(&raw.what_is_it, 240);
    let impact_of_delete = truncate_chars(&raw.impact_of_delete, 240);

    AiAdviceResult {
        display_name: truncate_chars(&raw.display_name, 40),
        vendor,
        advice_level,
        what_is_it: if what_is_it.is_empty() {
            "AI 未能提供明确用途描述，建议打开文件夹人工核实。".to_string()
        } else {
            what_is_it
        },
        impact_of_delete: if impact_of_delete.is_empty() {
            "删除前请先确认内部文件是否仍在使用。".to_string()
        } else {
            impact_of_delete
        },
    }
}

pub fn parse_ai_advice_from_chat_response(raw_http_body: &str) -> Result<AiAdviceResult, AdvisorError> {
    let root: Value = serde_json::from_str(raw_http_body)
        .map_err(|e| AdvisorError::InvalidResponse(format!("HTTP 响应不是合法 JSON: {e}")))?;
    let finish_reason = root
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|f| f.get("finish_reason"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let content = extract_message_content(&root).ok_or_else(|| {
        if finish_reason == "length" {
            AdvisorError::InvalidResponse(
                "模型在思考阶段耗尽输出长度，请切换对话模型（如 deepseek-chat）后重试".to_string(),
            )
        } else {
            AdvisorError::InvalidResponse("模型未返回有效文本内容".to_string())
        }
    })?;

    let no_think = strip_think_blocks(&content);

    // 1. 优先尝试所有完整平衡 JSON 对象（从后往前，规避前文思考中的花括号干扰）
    let candidates = extract_all_json_objects(&no_think);
    for candidate in candidates.into_iter().rev() {
        let sanitized = escape_raw_newlines_in_json_strings(candidate);
        if let Ok(raw) = serde_json::from_str::<RawLlmAdvice>(&sanitized) {
            return Ok(build_advice_from_raw(raw));
        }
    }

    // 2. 抢救因长度截断缺少闭合大括号的半截 JSON
    if let Some(salvaged) = salvage_truncated_json(&no_think) {
        return Ok(build_advice_from_raw(salvaged));
    }

    // 3. 纯中文自然语言回复优雅降级（仅限长文本有效描述，并强制只读 Unknown 保护）
    let plain_clean: String = no_think
        .replace("```json", "")
        .replace("```", "")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let cjk_count = plain_clean
        .chars()
        .filter(|c| ('\u{4E00}'..='\u{9FFF}').contains(c))
        .count();
    if plain_clean.chars().count() >= 20 && cjk_count >= 8 && !plain_clean.contains('{') {
        return Ok(AiAdviceResult {
            display_name: String::new(),
            vendor: None,
            advice_level: AiAdviceLevel::Unknown,
            what_is_it: truncate_chars(&plain_clean, 240),
            impact_of_delete:
                "AI 未按结构化风险格式返回，已默认保持只读保护；请结合上方说明并打开文件夹核实。"
                    .to_string(),
        });
    }

    let preview: String = no_think.trim().chars().take(80).collect();
    if finish_reason == "length" {
        return Err(AdvisorError::InvalidResponse(format!(
            "模型回复被长度截断且无法提取有效结论（建议改用 deepseek-chat）：{preview}"
        )));
    }
    Err(AdvisorError::InvalidResponse(format!(
        "模型回复中未找到合法 JSON 对象（返回摘要：{preview}）"
    )))
}

pub fn has_protected_descendant(store: &TreeStore, id: NodeId) -> bool {
    let mut stack: Vec<NodeId> = store.node(id).children.clone();
    while let Some(cur_id) = stack.pop() {
        let n = store.node(cur_id);
        let is_protected_risk = matches!(
            n.semantic.risk_level,
            RiskLevel::Red
                | RiskLevel::RecycleBin
                | RiskLevel::Yellow {
                    action: YellowAction::GuideOnly | YellowAction::SystemCleanTool
                }
        );
        let is_l1_or_virtual = matches!(
            n.semantic.source,
            SemanticSource::L1Builtin
                | SemanticSource::L1Fingerprint
                | SemanticSource::SystemVirtual
        );
        let is_l2_installed_or_l3_protected = matches!(n.semantic.source, SemanticSource::L2Registry)
            || (n.semantic.source == SemanticSource::L2PeSignature
                && !n.semantic.is_suspected_residual)
            || (n.semantic.source == SemanticSource::L3Ai
                && matches!(
                    n.semantic.ai_advice_level,
                    Some(AiAdviceLevel::CoreSystem | AiAdviceLevel::CautionData)
                ));
        if is_protected_risk || is_l1_or_virtual || is_l2_installed_or_l3_protected || n.is_reparse_point {
            return true;
        }
        for &child_id in &n.children {
            stack.push(child_id);
        }
    }
    false
}

pub fn apply_l3_safety_clamp(
    store: &TreeStore,
    id: NodeId,
    anchors: &AnchorMap,
    advice: &AiAdviceResult,
) -> SemanticInfo {
    let node = store.node(id);
    let full_path = store.full_path(id);

    let is_hardcoded_forbidden = assert_not_hardcoded_forbidden(&full_path, anchors).is_err();
    let is_inherently_protected = node.kind != NodeKind::Directory
        || node.is_reparse_point
        || matches!(
            node.semantic.risk_level,
            RiskLevel::Red
                | RiskLevel::RecycleBin
                | RiskLevel::Yellow {
                    action: YellowAction::GuideOnly | YellowAction::SystemCleanTool
                }
        )
        || is_hardcoded_forbidden
        || has_protected_descendant(store, id);

    let risk_level = if is_inherently_protected {
        if node.semantic.risk_level.is_red() {
            RiskLevel::Red
        } else {
            RiskLevel::Unknown
        }
    } else {
        match advice.advice_level {
            AiAdviceLevel::SafeCache => RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            },
            AiAdviceLevel::CautionData | AiAdviceLevel::CoreSystem | AiAdviceLevel::Unknown => {
                RiskLevel::Unknown
            }
        }
    };

    let display_name = if advice.display_name.trim().is_empty() {
        node.name.to_string()
    } else {
        advice.display_name.clone()
    };

    SemanticInfo {
        display_name,
        vendor: advice.vendor.clone().or_else(|| node.semantic.vendor.clone()),
        source: SemanticSource::L3Ai,
        risk_level,
        what_is_it: advice.what_is_it.clone(),
        impact_of_delete: advice.impact_of_delete.clone(),
        migration_guide_slug: None,
        is_suspected_residual: false,
        rule_id: None,
        ai_advice_level: Some(advice.advice_level),
    }
}

fn is_word_boundary_byte(b: Option<u8>) -> bool {
    match b {
        None => true,
        Some(ch) => !ch.is_ascii_alphanumeric(),
    }
}

fn replace_username_ci(input: &str, user_name: &str) -> String {
    if user_name.is_empty() {
        return input.to_string();
    }
    if user_name.is_ascii() {
        let needle_lower = user_name.to_ascii_lowercase();
        let needle_len = needle_lower.len();
        let require_word_boundary = needle_len < 4;
        let mut out = String::with_capacity(input.len());
        let mut pos = 0;
        let bytes = input.as_bytes();
        while pos < input.len() {
            let boundary_ok = if require_word_boundary {
                let prev = if pos > 0 { Some(bytes[pos - 1]) } else { None };
                let next = bytes.get(pos + needle_len).copied();
                is_word_boundary_byte(prev) && is_word_boundary_byte(next)
            } else {
                true
            };
            if boundary_ok
                && pos + needle_len <= input.len()
                && input.is_char_boundary(pos)
                && input.is_char_boundary(pos + needle_len)
                && bytes[pos..pos + needle_len].eq_ignore_ascii_case(needle_lower.as_bytes())
            {
                out.push_str("<USER>");
                pos += needle_len;
            } else if let Some(ch) = input[pos..].chars().next() {
                out.push(ch);
                pos += ch.len_utf8();
            } else {
                break;
            }
        }
        out
    } else {
        input.replace(user_name, "<USER>")
    }
}

pub fn build_sanitized_features(
    store: &TreeStore,
    id: NodeId,
    anchors: &AnchorMap,
) -> SanitizedDirFeatures {
    let raw_full = store.full_path(id);
    let raw_clean = raw_full
        .strip_prefix(r"\\?\")
        .unwrap_or(&raw_full)
        .replace('/', "\\");
    let norm = normalize_win_path(&raw_clean);

    let mut masked = None;
    for (key, token) in [
        ("LOCAL_APPDATA", "%LOCALAPPDATA%"),
        ("APPDATA", "%APPDATA%"),
        ("USER_PROFILE", "%USERPROFILE%"),
        ("PROGRAM_DATA", "%ProgramData%"),
        ("PROGRAM_FILES_X86", "%ProgramFiles(x86)%"),
        ("PROGRAM_FILES", "%ProgramFiles%"),
        ("SYSTEM_ROOT", "%SystemRoot%"),
    ] {
        if let Some(base) = anchors.get(key) {
            let boundary_match = norm == base
                || (norm.starts_with(base) && norm.as_bytes().get(base.len()) == Some(&b'\\'));
            if boundary_match {
                let tail = if raw_clean.len() >= base.len() && raw_clean.is_char_boundary(base.len())
                {
                    &raw_clean[base.len()..]
                } else {
                    &norm[base.len()..]
                };
                let clean_tail = replace_username_ci(&tail.replace('\\', "/"), &anchors.user_name);
                masked = Some(format!("{token}{clean_tail}"));
                break;
            }
        }
    }

    let masked_rel_path = masked.unwrap_or_else(|| {
        replace_username_ci(&raw_clean.replace('\\', "/"), &anchors.user_name)
    });

    let node = store.node(id);
    let child_dir_names = node
        .children
        .iter()
        .copied()
        .filter(|&cid| store.node(cid).kind == NodeKind::Directory)
        .take(15)
        .map(|cid| replace_username_ci(store.node(cid).name.as_ref(), &anchors.user_name))
        .collect();

    let top_extensions = node
        .top_exts
        .iter()
        .filter(|(eid, pct)| *eid != 0 && *pct > 0)
        .map(|(eid, pct)| (store.ext_name(*eid).to_string(), (*pct as f32) / 10.0))
        .collect();

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days_since_modified = if node.latest_mtime > 0 && now_secs > node.latest_mtime {
        ((now_secs - node.latest_mtime) / 86400) as u32
    } else {
        0
    };

    let has_l2_signature = matches!(
        node.semantic.source,
        SemanticSource::L2Registry | SemanticSource::L2PeSignature
    );
    let pe_product = if has_l2_signature {
        let dn = node.semantic.display_name.trim();
        if dn.is_empty() {
            None
        } else {
            Some(replace_username_ci(dn, &anchors.user_name))
        }
    } else {
        None
    };
    let pe_company = if has_l2_signature {
        node.semantic
            .vendor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| replace_username_ci(s, &anchors.user_name))
    } else {
        None
    };

    SanitizedDirFeatures {
        masked_rel_path,
        total_size_bytes: node.total_disk_size,
        file_count: node.file_count,
        child_dir_names,
        top_extensions,
        pe_company,
        pe_product,
        days_since_modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::models::{NodeKind, RiskLevel, SemanticSource, YellowAction};
    use crate::store::TreeStore;

    #[test]
    fn test_l3_sanitized_features_strips_username() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\AliceRealName");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let user = store.add_node(Some(users), "AliceRealName", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(user), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let acme = store.add_node(Some(local), "Acme", NodeKind::Directory, 0, 10, false);
        let temp = store.add_node(Some(acme), "Temp", NodeKind::Directory, 0, 10, false);
        for i in 0..20 {
            store.add_node(
                Some(temp),
                &format!("sub_{i}"),
                NodeKind::Directory,
                1024,
                10,
                false,
            );
        }
        store.finalize_rollup(20 * 1024, true);

        let features = build_sanitized_features(&store, temp, &anchors);
        assert!(!features.masked_rel_path.contains("AliceRealName"));
        assert_eq!(features.masked_rel_path, "%LOCALAPPDATA%/Acme/Temp");
        assert!(features.child_dir_names.len() <= 15);
    }

    #[test]
    fn test_sanitized_features_strips_username_in_children_and_omits_empty_pe_product() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\AliceRealName");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let user = store.add_node(Some(users), "AliceRealName", NodeKind::Directory, 0, 10, false);
        let custom = store.add_node(Some(user), "MyTool", NodeKind::Directory, 0, 10, false);
        store.add_node(
            Some(custom),
            "cache_alicerealname_profile",
            NodeKind::Directory,
            0,
            10,
            false,
        );
        store.record_small_file(custom, "dat", 4096, 10);
        store.finalize_rollup(4096, true);

        let features = build_sanitized_features(&store, custom, &anchors);
        assert_eq!(features.total_size_bytes, 4096);
        assert_eq!(features.file_count, 1);
        assert_eq!(features.pe_product, None);
        assert_eq!(features.child_dir_names, vec!["cache_<USER>_profile"]);
    }

    #[test]
    fn test_parse_ai_advice_strips_think_tags_and_markdown_fences() {
        let wrapped = r#"{
            "choices": [{
                "message": {
                    "content": "<think>先分析目录扩展名...</think>\n```json\n{\"displayName\":\"着色器渲染缓存\",\"vendor\":\"Acme Studio\",\"adviceLevel\":\"safeCache\",\"whatIsIt\":\"显卡着色器编译后的临时缓存。\",\"impactOfDelete\":\"删除后下次启动软件会自动重新生成，无数据丢失风险。\"}\n```"
                }
            }]
        }"#;
        let parsed = parse_ai_advice_from_chat_response(wrapped).expect("parse wrapped json");
        assert_eq!(parsed.display_name, "着色器渲染缓存");
        assert_eq!(parsed.vendor.as_deref(), Some("Acme Studio"));
        assert_eq!(parsed.advice_level, AiAdviceLevel::SafeCache);
        assert!(parsed.what_is_it.contains("缓存"));

        let bad = r#"{"choices":[{"message":{"content":"这不是合法的 JSON"}}]}"#;
        assert!(matches!(
            parse_ai_advice_from_chat_response(bad),
            Err(AdvisorError::InvalidResponse(_))
        ));
    }

    #[test]
    fn test_safety_clamp_caps_safe_cache_to_yellow_and_blocks_protected_subtree() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let admin = store.add_node(Some(users), "Admin", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(admin), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);

        // 1. 普通未知目录
        let unknown_cache = store.add_node(Some(local), "UnknownToolCache", NodeKind::Directory, 0, 10, false);
        store.record_small_file(unknown_cache, "tmp", 1024, 10);

        // 2. 父目录 Edge 下含 L1 Red 子目录 User Data
        let ms = store.add_node(Some(local), "Microsoft", NodeKind::Directory, 0, 10, false);
        let edge = store.add_node(Some(ms), "Edge", NodeKind::Directory, 0, 10, false);
        let user_data = store.add_node(Some(edge), "User Data", NodeKind::Directory, 0, 10, false);
        store.record_small_file(user_data, "db", 2048, 10);

        // 3. 重解析点目录
        let sym_dir = store.add_node(Some(local), "LinkedDir", NodeKind::Directory, 0, 10, true);

        // 4. 原 L2 误报残留目录
        let portable = store.add_node(Some(local), "PortableApp", NodeKind::Directory, 0, 10, false);

        store.finalize_rollup(3072, true);

        store.node_mut(user_data).semantic = SemanticInfo {
            display_name: "Edge 书签与密码".to_string(),
            vendor: Some("Microsoft".to_string()),
            source: SemanticSource::L1Builtin,
            risk_level: RiskLevel::Red,
            what_is_it: "关键浏览器数据".to_string(),
            impact_of_delete: "不可删".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: Some("edge_user_data".to_string()),
            ai_advice_level: None,
        };
        store.node_mut(portable).semantic = SemanticInfo {
            display_name: "[PortableApp] 疑似已卸载软件残留".to_string(),
            vendor: Some("PortableApp".to_string()),
            source: SemanticSource::L2PeSignature,
            risk_level: RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            },
            what_is_it: "疑似残留".to_string(),
            impact_of_delete: "确认后清理".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: true,
            rule_id: None,
            ai_advice_level: None,
        };

        let safe_advice = AiAdviceResult {
            display_name: "临时渲染缓存".to_string(),
            vendor: Some("UnknownTool".to_string()),
            advice_level: AiAdviceLevel::SafeCache,
            what_is_it: "软件临时缓存".to_string(),
            impact_of_delete: "删除后自动重建".to_string(),
        };

        // 断言 1: 普通目录 SafeCache 最高封顶 Yellow::ConfirmRecycle，绝不为 Green
        let s1 = apply_l3_safety_clamp(&store, unknown_cache, &anchors, &safe_advice);
        assert_eq!(s1.source, SemanticSource::L3Ai);
        assert_eq!(
            s1.risk_level,
            RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle
            }
        );
        assert!(!s1.risk_level.is_green());

        // 断言 2: 父目录含 L1 Red 子孙时，即使 AI 误判 SafeCache 也强制锁为只读 Unknown
        assert!(has_protected_descendant(&store, edge));
        let s2 = apply_l3_safety_clamp(&store, edge, &anchors, &safe_advice);
        assert_eq!(s2.risk_level, RiskLevel::Unknown);
        assert_eq!(s2.source, SemanticSource::L3Ai);

        // 断言 3: 重解析点目录禁止解锁
        let s3 = apply_l3_safety_clamp(&store, sym_dir, &anchors, &safe_advice);
        assert_eq!(s3.risk_level, RiskLevel::Unknown);

        // 断言 4: 原 L2 误报残留经 AI 识别为 CoreSystem 后收紧回 Unknown 且清除误报标记
        let core_advice = AiAdviceResult {
            display_name: "绿色便携软件主程序".to_string(),
            vendor: Some("PortableDev".to_string()),
            advice_level: AiAdviceLevel::CoreSystem,
            what_is_it: "便携软件主程序目录".to_string(),
            impact_of_delete: "删除后程序无法运行".to_string(),
        };
        let s4 = apply_l3_safety_clamp(&store, portable, &anchors, &core_advice);
        assert_eq!(s4.risk_level, RiskLevel::Unknown);
        assert!(!s4.is_suspected_residual);
        assert_eq!(s4.ai_advice_level, Some(AiAdviceLevel::CoreSystem));
    }

    #[test]
    fn test_sanitized_features_handles_locallow_short_username_and_l3_no_feedback() {
        // 1. 短用户名 "an" 与真实目录 AppData\LocalLow\Android\CleanMap
        let anchors_short = AnchorMap::for_path_for_test(r"C:\Users\an");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let u = store.add_node(Some(users), "an", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(u), "AppData", NodeKind::Directory, 0, 10, false);
        let locallow = store.add_node(Some(appdata), "LocalLow", NodeKind::Directory, 0, 10, false);
        let android = store.add_node(Some(locallow), "Android", NodeKind::Directory, 0, 10, false);
        let cleanmap = store.add_node(Some(android), "CleanMap", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(cleanmap), "Android", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(cleanmap), "an", NodeKind::Directory, 0, 10, false);
        store.record_small_file(cleanmap, "dat", 1024, 10);
        store.finalize_rollup(1024, true);

        // 模拟已被 L3Ai 标记过，再次提取特征时不应把旧 AI 猜测当作 PE 签名回喂
        store.node_mut(cleanmap).semantic.source = SemanticSource::L3Ai;
        store.node_mut(cleanmap).semantic.display_name = "旧AI猜测".to_string();
        store.node_mut(cleanmap).semantic.vendor = Some("旧厂商".to_string());

        let feat = build_sanitized_features(&store, cleanmap, &anchors_short);
        assert_eq!(feat.masked_rel_path, "%USERPROFILE%/AppData/LocalLow/Android/CleanMap");
        assert_eq!(feat.child_dir_names, vec!["Android", "<USER>"]);
        assert_eq!(feat.pe_product, None);
        assert_eq!(feat.pe_company, None);

        // 2. 用户名 "User" 不得破坏 %USERPROFILE% / %LOCALAPPDATA% 环境变量占位符
        let anchors_user = AnchorMap::for_path_for_test(r"C:\Users\User");
        let mut store2 = TreeStore::new("C:\\");
        let r2 = store2.root_id();
        let us2 = store2.add_node(Some(r2), "Users", NodeKind::Directory, 0, 10, false);
        let u2 = store2.add_node(Some(us2), "User", NodeKind::Directory, 0, 10, false);
        let tool = store2.add_node(Some(u2), "MyApp", NodeKind::Directory, 0, 10, false);
        store2.finalize_rollup(0, true);
        let feat2 = build_sanitized_features(&store2, tool, &anchors_user);
        assert_eq!(feat2.masked_rel_path, "%USERPROFILE%/MyApp");
    }

    #[test]
    fn test_safety_clamp_blocks_parent_of_l2_installed_or_l3_core_descendant() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let parent = store.add_node(Some(root), "SuiteParent", NodeKind::Directory, 0, 10, false);
        let child_l2 = store.add_node(Some(parent), "InstalledSub", NodeKind::Directory, 0, 10, false);
        store.record_small_file(child_l2, "exe", 4096, 10);
        store.finalize_rollup(4096, true);

        store.node_mut(child_l2).semantic = SemanticInfo {
            display_name: "[DemoApp] 数据或安装目录".to_string(),
            vendor: Some("Demo".to_string()),
            source: SemanticSource::L2Registry,
            risk_level: RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            },
            what_is_it: "已安装软件".to_string(),
            impact_of_delete: "影响运行".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: None,
            ai_advice_level: None,
        };

        let safe_advice = AiAdviceResult {
            display_name: "误判缓存".to_string(),
            vendor: None,
            advice_level: AiAdviceLevel::SafeCache,
            what_is_it: "缓存".to_string(),
            impact_of_delete: "可删".to_string(),
        };
        assert!(has_protected_descendant(&store, parent));
        let clamped = apply_l3_safety_clamp(&store, parent, &anchors, &safe_advice);
        assert_eq!(clamped.risk_level, RiskLevel::Unknown);
    }

    #[test]
    fn test_parse_ai_advice_handles_orphan_think_truncated_json_and_plain_text_fallback() {
        // 1. 仅含闭合 </think> 且思考段落中夹杂花括号噪声，正文才是目标 JSON
        let orphan_think = r#"{
            "choices": [{
                "message": {
                    "content": "思考过程提到 {not_json} 干扰信息</think>\n{\"displayName\":\"腾讯下载组件\",\"vendor\":\"Tencent\",\"adviceLevel\":\"cautionData\",\"whatIsIt\":\"腾讯系游戏与软件的后台下载模块目录。\",\"impactOfDelete\":\"删除后部分腾讯软件更新可能需重新拉取组件。\"}"
                }
            }]
        }"#;
        let p1 = parse_ai_advice_from_chat_response(orphan_think).expect("parse after </think>");
        assert_eq!(p1.display_name, "腾讯下载组件");
        assert_eq!(p1.advice_level, AiAdviceLevel::CautionData);

        // 2. 因输出长度截断缺少结尾 } 的半截 JSON 仍应能抢救关键字段
        let truncated = r#"{
            "choices": [{
                "finish_reason": "length",
                "message": {
                    "content": "{\"displayName\":\"显卡着色器缓存\",\"vendor\":\"NVIDIA\",\"adviceLevel\":\"safeCache\",\"whatIsIt\":\"用于加速游戏加载的临时编译缓存\",\"impactOfDelete\":\"删除后会自动重新"
                }
            }]
        }"#;
        let p2 = parse_ai_advice_from_chat_response(truncated).expect("salvage truncated json");
        assert_eq!(p2.display_name, "显卡着色器缓存");
        assert_eq!(p2.advice_level, AiAdviceLevel::SafeCache);
        assert!(p2.what_is_it.contains("缓存"));

        // 3. 模型返回纯中文非 JSON 说明时，应降级展示中文解读并保持 Unknown 只读保护
        let plain_cn = r#"{
            "choices": [{
                "message": {
                    "content": "该目录通常是腾讯系列软件的公共组件与下载缓存目录，里面可能存放多款腾讯应用的共享数据，删除前请先确认是否仍在使用相关软件。"
                }
            }]
        }"#;
        let p3 = parse_ai_advice_from_chat_response(plain_cn).expect("fallback plain chinese");
        assert_eq!(p3.advice_level, AiAdviceLevel::Unknown);
        assert!(p3.what_is_it.contains("腾讯系列软件"));
    }
}
