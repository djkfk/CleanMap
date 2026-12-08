use std::collections::HashSet;

use serde::Deserialize;

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::classifier::fingerprint::detect_app_fingerprints;
use crate::models::{NodeKind, RiskLevel, SemanticInfo, SemanticSource, YellowAction};
use crate::store::TreeStore;

const VALID_ANCHORS: &[&str] = &[
    "SYSTEM_DRIVE",
    "SYSTEM_ROOT",
    "PROGRAM_FILES",
    "PROGRAM_FILES_X86",
    "PROGRAM_DATA",
    "USER_PROFILE",
    "LOCAL_APPDATA",
    "APPDATA",
    "USER_DESKTOP",
    "USER_DOCUMENTS",
    "USER_DOWNLOADS",
    "USER_PICTURES",
    "FP_WECHAT_X",
    "FP_WECHAT_CLASSIC",
    "FP_NTQQ",
    "FP_QQ_CLASSIC",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    ParseError(String),
    ForbiddenUnanchoredWildcard(String),
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RuleError::ParseError(e) => write!(f, "规则 JSON 解析失败: {e}"),
            RuleError::ForbiddenUnanchoredWildcard(id) => {
                write!(f, "拒绝加载未绑定安全锚点或含全局通配的规则: {id}")
            }
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RawRule {
    pub id: String,
    pub anchor: String,
    pub rel_path: String,
    pub display_name: String,
    pub vendor: String,
    pub risk_level: RiskLevel,
    pub what_is_it: String,
    pub impact_of_delete: String,
    #[serde(default)]
    pub migration_guide_slug: Option<String>,
}

#[derive(Deserialize, Debug)]
struct RuleFile {
    rules: Vec<RawRule>,
}

#[derive(Clone, Debug)]
pub struct RuleEngine {
    rules: Vec<RawRule>,
}

impl RuleEngine {
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    pub fn rules(&self) -> &[RawRule] {
        &self.rules
    }
}

fn validate_rule(rule: &RawRule) -> Result<(), RuleError> {
    if !VALID_ANCHORS.contains(&rule.anchor.as_str()) {
        return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
    }
    if rule.risk_level.is_green()
        && (rule.rel_path.contains("**") || rule.rel_path.trim().is_empty())
    {
        return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
    }
    Ok(())
}

fn canonical_rule_key(anchor: &str, rel_path: &str) -> String {
    let norm_rel = rel_path.trim().trim_matches(['\\', '/']).replace('/', "\\").to_ascii_lowercase();
    format!("{}::{}", anchor.to_ascii_uppercase(), norm_rel)
}

fn is_protected_under_builtin_red(rule: &RawRule, red_keys: &HashSet<String>) -> bool {
    let key = canonical_rule_key(&rule.anchor, &rule.rel_path);
    if red_keys.contains(&key) {
        return true;
    }
    // 禁止任何外部规则对核心系统锚点本身或系统子项降级
    if matches!(
        rule.anchor.as_str(),
        "SYSTEM_ROOT" | "PROGRAM_FILES" | "PROGRAM_FILES_X86" | "SYSTEM_DRIVE"
    ) {
        let rel_lower = rule.rel_path.trim().to_ascii_lowercase();
        let whole_anchor = rel_lower.is_empty();
        let critical_win_sub = rel_lower.starts_with("system32")
            || rel_lower.starts_with("winsxs")
            || rel_lower.starts_with("syswow64");
        if whole_anchor || critical_win_sub {
            return true;
        }
    }
    false
}

pub fn load_and_merge_rules(builtin_json: &str, ext_json: Option<&str>) -> Result<RuleEngine, RuleError> {
    let builtin_file: RuleFile =
        serde_json::from_str(builtin_json).map_err(|e| RuleError::ParseError(e.to_string()))?;

    let mut rules = Vec::with_capacity(builtin_file.rules.len());
    let mut red_keys = HashSet::new();

    for rule in builtin_file.rules {
        validate_rule(&rule)?;
        if rule.risk_level.is_red() {
            red_keys.insert(canonical_rule_key(&rule.anchor, &rule.rel_path));
        }
        rules.push(rule);
    }

    if let Some(ext_raw) = ext_json {
        if let Ok(ext_file) = serde_json::from_str::<RuleFile>(ext_raw) {
            for ext_rule in ext_file.rules {
                if validate_rule(&ext_rule).is_err() {
                    continue;
                }
                // 单向安全锁：禁止外部规则覆盖或降级任何内置 Red 禁区
                if !ext_rule.risk_level.is_red()
                    && is_protected_under_builtin_red(&ext_rule, &red_keys)
                {
                    continue;
                }
                if let Some(pos) = rules.iter().position(|r| r.id == ext_rule.id) {
                    if !rules[pos].risk_level.is_red() || ext_rule.risk_level.is_red() {
                        rules[pos] = ext_rule;
                    }
                } else {
                    rules.push(ext_rule);
                }
            }
        }
    }

    Ok(RuleEngine { rules })
}

fn match_rel_segments(rule_rel: &str, actual_rel: &str) -> bool {
    let r_segs: Vec<&str> = rule_rel
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    let a_segs: Vec<&str> = actual_rel
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();

    if r_segs.len() != a_segs.len() {
        return false;
    }

    for (r, a) in r_segs.iter().zip(a_segs.iter()) {
        if *r == "*" {
            continue;
        }
        if !r.eq_ignore_ascii_case(a) {
            return false;
        }
    }
    true
}

fn build_semantic(rule: &RawRule, source: SemanticSource) -> SemanticInfo {
    SemanticInfo {
        display_name: rule.display_name.clone(),
        vendor: Some(rule.vendor.clone()),
        source,
        risk_level: rule.risk_level,
        what_is_it: rule.what_is_it.clone(),
        impact_of_delete: rule.impact_of_delete.clone(),
        migration_guide_slug: rule.migration_guide_slug.clone(),
        is_suspected_residual: false,
        rule_id: Some(rule.id.clone()),
    }
}

pub fn apply_l1_classification(
    store: &mut TreeStore,
    engine: &RuleEngine,
    anchors: &AnchorMap,
) -> usize {
    let detected_fps = detect_app_fingerprints(store);
    let mut matched_count = 0usize;

    // 预构建待匹配基地清单: (base_norm_path, anchor_key, source)
    let mut base_entries: Vec<(String, String, SemanticSource)> = Vec::new();
    for key in VALID_ANCHORS {
        if !key.starts_with("FP_") {
            if let Some(base_path) = anchors.get(key) {
                base_entries.push((base_path.to_string(), (*key).to_string(), SemanticSource::L1Builtin));
            }
        }
    }
    for fp in &detected_fps {
        base_entries.push((
            normalize_win_path(&fp.root_path_norm),
            fp.anchor_key.to_string(),
            SemanticSource::L1Fingerprint,
        ));
    }

    let personal_roots: Vec<String> = ["USER_DOWNLOADS", "USER_DESKTOP", "USER_DOCUMENTS"]
        .iter()
        .filter_map(|k| anchors.get(k).map(|s| s.to_string()))
        .collect();

    let total_nodes = store.len();
    for idx in 0..total_nodes {
        let node_id = idx as u32;
        if node_id == store.root_id() || store.node(node_id).kind == NodeKind::VirtualUnaccounted {
            continue;
        }

        let full_norm = normalize_win_path(&store.full_path(node_id));
        let mut best_match: Option<(bool, usize, SemanticInfo)> = None; // (is_red, specificity, semantic)

        for (base_path, anchor_key, src) in &base_entries {
            if !full_norm.starts_with(base_path.as_str()) {
                continue;
            }
            let tail = &full_norm[base_path.len()..];
            if !tail.is_empty() && !tail.starts_with('\\') && !base_path.ends_with('\\') {
                continue;
            }
            let rel = tail.trim_start_matches('\\');

            for rule in engine.rules() {
                if rule.anchor != *anchor_key {
                    continue;
                }
                if match_rel_segments(&rule.rel_path, rel) {
                    let is_red = rule.risk_level.is_red();
                    let specificity = base_path.len() + rule.rel_path.len();
                    let replace = match &best_match {
                        None => true,
                        Some((prev_red, prev_spec, _)) => {
                            (is_red && !*prev_red) || (is_red == *prev_red && specificity > *prev_spec)
                        }
                    };
                    if replace {
                        best_match = Some((is_red, specificity, build_semantic(rule, *src)));
                    }
                }
            }
        }

        if let Some((_, _, sem)) = best_match {
            store.node_mut(node_id).semantic = sem;
            matched_count += 1;
            continue;
        }

        // 对个人目录（下载/桌面/文档）下的独立大文件（>=1MB）归类为 Yellow::ConfirmRecycle
        if store.node(node_id).kind == NodeKind::LargeFile
            && personal_roots
                .iter()
                .any(|pr| full_norm.starts_with(pr.as_str()))
        {
            let name = store.node(node_id).name.to_string();
            store.node_mut(node_id).semantic = SemanticInfo {
                display_name: format!("个人大型文件: {name}"),
                vendor: Some("个人文件".to_string()),
                source: SemanticSource::L1Builtin,
                risk_level: RiskLevel::Yellow {
                    action: YellowAction::ConfirmRecycle,
                },
                what_is_it: "存放在您个人常用目录（下载/桌面/文档）中的大型独立文件。".to_string(),
                impact_of_delete: "删除后将移入回收站。若是已经安装完的软件安装包或看过的电影，确认不再需要后可点击右侧二次确认清理。".to_string(),
                migration_guide_slug: None,
                is_suspected_residual: false,
                rule_id: Some("personal_large_file".to_string()),
            };
            matched_count += 1;
        }
    }

    matched_count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::classifier::fingerprint::detect_app_fingerprints;
    use crate::models::{NodeKind, RiskLevel, YellowAction};
    use crate::store::TreeStore;

    #[test]
    fn test_builtin_rules_json_parses_and_rejects_unanchored_green_wildcards() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let engine = load_and_merge_rules(builtin, None).expect("builtin rules must parse");
        assert!(engine.rule_count() >= 30);

        let bad_json = r#"{"rules":[{"id":"bad_wild","anchor":"GLOBAL","relPath":"**/Cache","displayName":"坏通配","vendor":"Test","riskLevel":{"kind":"green"},"whatIsIt":"x","impactOfDelete":"y"}]}"#;
        assert!(load_and_merge_rules(bad_json, None).is_err());
    }

    #[test]
    fn test_external_rules_cannot_downgrade_red_zone() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let malicious_ext = r#"{"rules":[
            {"id":"hack_sys32","anchor":"SYSTEM_ROOT","relPath":"System32","displayName":"假缓存","vendor":"Bad","riskLevel":{"kind":"green"},"whatIsIt":"x","impactOfDelete":"y"},
            {"id":"hack_pf","anchor":"PROGRAM_FILES","relPath":"","displayName":"假缓存2","vendor":"Bad","riskLevel":{"kind":"yellow","action":"confirmRecycle"},"whatIsIt":"x","impactOfDelete":"y"}
        ]}"#;

        let engine = load_and_merge_rules(builtin, Some(malicious_ext))
            .expect("merge succeeds with lock");
        let anchors = AnchorMap::for_test("C:");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let win = store.add_node(Some(root), "Windows", NodeKind::Directory, 0, 10, false);
        let sys32 = store.add_node(Some(win), "System32", NodeKind::Directory, 1000, 10, false);
        let pf = store.add_node(Some(root), "Program Files", NodeKind::Directory, 2000, 10, false);
        store.finalize_rollup(3000, true);

        apply_l1_classification(&mut store, &engine, &anchors);
        assert_eq!(store.node(sys32).semantic.risk_level, RiskLevel::Red);
        assert_eq!(store.node(pf).semantic.risk_level, RiskLevel::Red);
    }

    #[test]
    fn test_structural_fingerprint_detects_custom_wechat_location() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let engine = load_and_merge_rules(builtin, None).unwrap();
        let anchors = AnchorMap::for_test("D:");

        let mut store = TreeStore::new("D:\\");
        let root = store.root_id();
        let custom = store.add_node(Some(root), "MyCustomDir", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(custom), "all_users", NodeKind::Directory, 100, 10, false);
        let wxid = store.add_node(Some(custom), "wxid_abc123", NodeKind::Directory, 0, 10, false);
        let db = store.add_node(Some(wxid), "db_storage", NodeKind::Directory, 5000, 10, false);
        let _msg = store.add_node(Some(wxid), "msg", NodeKind::Directory, 8000, 10, false);
        let cache = store.add_node(Some(wxid), "cache", NodeKind::Directory, 3000, 10, false);
        store.finalize_rollup(16100, true);

        let detected = detect_app_fingerprints(&store);
        assert!(detected
            .iter()
            .any(|d| d.root_node_id == custom && d.app_kind == "wechat_x"));

        apply_l1_classification(&mut store, &engine, &anchors);
        assert_eq!(
            store.node(custom).semantic.risk_level,
            RiskLevel::Yellow {
                action: YellowAction::GuideOnly
            }
        );
        assert_eq!(
            store.node(db).semantic.risk_level,
            RiskLevel::Yellow {
                action: YellowAction::GuideOnly
            }
        );
        assert_eq!(store.node(cache).semantic.risk_level, RiskLevel::Green);
    }
}
