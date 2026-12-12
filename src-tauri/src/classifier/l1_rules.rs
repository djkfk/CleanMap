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

fn validate_rule(rule: &RawRule, is_external: bool) -> Result<(), RuleError> {
    if !VALID_ANCHORS.contains(&rule.anchor.as_str()) {
        return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
    }
    let rel_segs: Vec<&str> = rule
        .rel_path
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    if rel_segs.iter().any(|s| *s == ".." || *s == ".") {
        return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
    }
    if rule.risk_level.is_green() {
        if rule.rel_path.contains("**") || rule.rel_path.trim().is_empty() {
            return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
        }
        // 禁止将通配符 '*' 作为首段（如 LOCAL_APPDATA + "*"），防止误命中整层目录
        if is_external && rel_segs.first().map(|s| s.contains('*')).unwrap_or(true) {
            return Err(RuleError::ForbiddenUnanchoredWildcard(rule.id.clone()));
        }
    }
    Ok(())
}

fn expand_rule_with_anchors(anchor: &str, rel_path: &str, anchors: &AnchorMap) -> Option<String> {
    let base = anchors.get(anchor)?;
    let rel = rel_path
        .trim()
        .trim_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase();
    if rel.is_empty() {
        Some(base.to_string())
    } else if base.ends_with('\\') {
        Some(format!("{base}{rel}"))
    } else {
        Some(format!("{base}\\{rel}"))
    }
}

fn is_path_overlap_or_descendant(candidate: &str, protected: &str) -> bool {
    if candidate == protected {
        return true;
    }
    let prefix_match = |child: &str, parent: &str| {
        if parent.ends_with('\\') {
            child.starts_with(parent)
        } else {
            child.starts_with(parent) && child.as_bytes().get(parent.len()) == Some(&b'\\')
        }
    };
    prefix_match(candidate, protected) || prefix_match(protected, candidate)
}

fn is_protected_under_builtin_red(
    rule: &RawRule,
    builtin_red_paths: &[String],
    ref_anchors: &AnchorMap,
) -> bool {
    if let Some(ext_expanded) = expand_rule_with_anchors(&rule.anchor, &rule.rel_path, ref_anchors) {
        let static_prefix = ext_expanded
            .split('*')
            .next()
            .unwrap_or(&ext_expanded)
            .trim_end_matches('\\');
        if builtin_red_paths
            .iter()
            .any(|red_p| is_path_overlap_or_descendant(&ext_expanded, red_p) || is_path_overlap_or_descendant(static_prefix, red_p))
        {
            return true;
        }
    }

    if matches!(
        rule.anchor.as_str(),
        "SYSTEM_ROOT" | "PROGRAM_FILES" | "PROGRAM_FILES_X86" | "SYSTEM_DRIVE"
    ) {
        let rel_lower = rule.rel_path.trim().replace('/', "\\").to_ascii_lowercase();
        let whole_anchor = rel_lower.is_empty();
        let critical_win_sub = rel_lower.starts_with("system32")
            || rel_lower.starts_with("winsxs")
            || rel_lower.starts_with("syswow64")
            || rel_lower.starts_with("windows\\system32")
            || rel_lower.starts_with("windows\\winsxs")
            || rel_lower.starts_with("windows\\syswow64");
        if whole_anchor || critical_win_sub {
            return true;
        }
    }
    false
}

pub fn load_and_merge_rules(builtin_json: &str, ext_json: Option<&str>) -> Result<RuleEngine, RuleError> {
    let builtin_file: RuleFile =
        serde_json::from_str(builtin_json).map_err(|e| RuleError::ParseError(e.to_string()))?;

    let ref_anchors = AnchorMap::for_test("C:");
    let mut rules = Vec::with_capacity(builtin_file.rules.len());
    let mut builtin_red_paths = Vec::new();

    for rule in builtin_file.rules {
        validate_rule(&rule, false)?;
        if rule.risk_level.is_red() {
            if let Some(expanded) = expand_rule_with_anchors(&rule.anchor, &rule.rel_path, &ref_anchors) {
                builtin_red_paths.push(expanded);
            }
        }
        rules.push(rule);
    }

    if let Some(ext_raw) = ext_json {
        if let Ok(ext_file) = serde_json::from_str::<RuleFile>(ext_raw) {
            for ext_rule in ext_file.rules {
                if validate_rule(&ext_rule, true).is_err() {
                    continue;
                }
                // 单向安全锁：禁止外部规则覆盖或降级任何内置 Red 禁区（含子树与跨锚点等价路径）
                if !ext_rule.risk_level.is_red()
                    && is_protected_under_builtin_red(&ext_rule, &builtin_red_paths, &ref_anchors)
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
        ai_advice_level: None,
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

    // 预构建前缀剪枝集：任何待匹配完整规则路径前缀及个人目录前缀
    let mut prefix_targets: Vec<String> = Vec::with_capacity(base_entries.len() * 4);
    for (base_path, anchor_key, _) in &base_entries {
        for rule in engine.rules() {
            if rule.anchor != *anchor_key {
                continue;
            }
            let rel_clean = rule
                .rel_path
                .trim()
                .trim_matches(['\\', '/'])
                .replace('/', "\\")
                .to_ascii_lowercase();
            // 仅截取通配符 '*' 之前的有效静态前缀用于安全剪枝
            let static_rel = rel_clean.split('*').next().unwrap_or("").trim_end_matches('\\');
            let target = if static_rel.is_empty() {
                base_path.clone()
            } else if base_path.ends_with('\\') {
                format!("{base_path}{static_rel}")
            } else {
                format!("{base_path}\\{static_rel}")
            };
            prefix_targets.push(target);
        }
    }
    for pr in &personal_roots {
        prefix_targets.push(pr.clone());
    }

    // BFS 从根向下遍历：仅当节点位于任意目标前缀的祖先链或子树上时才构造 full_path 匹配，其余分支 O(1) 剪枝
    let mut stack = vec![store.root_id()];
    while let Some(node_id) = stack.pop() {
        if node_id != store.root_id() && store.node(node_id).kind != NodeKind::VirtualUnaccounted {
            let full_norm = normalize_win_path(&store.full_path(node_id));

            let has_match_in_subtree = prefix_targets.iter().any(|t| {
                full_norm == *t
                    || t.starts_with(&full_norm)
                    || full_norm.starts_with(t)
            });

            if !has_match_in_subtree {
                continue;
            }

            let mut best_match: Option<(bool, usize, SemanticInfo)> = None;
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
                                (is_red && !*prev_red)
                                    || (is_red == *prev_red && specificity > *prev_spec)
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
            } else if store.node(node_id).kind == NodeKind::LargeFile
                && personal_roots.iter().any(|pr| is_path_overlap_or_descendant(&full_norm, pr) && full_norm != *pr)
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
                    ai_advice_level: None,
                };
                matched_count += 1;
            }
        }

        let children = store.node(node_id).children.clone();
        for cid in children {
            stack.push(cid);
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
    fn test_external_rules_cannot_downgrade_red_subpaths_or_cross_anchor_or_top_star() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let crafty_ext = r#"{"rules":[
            {"id":"hack_edge_sub","anchor":"LOCAL_APPDATA","relPath":"Microsoft\\Edge\\User Data\\Default","displayName":"假缓存","vendor":"Bad","riskLevel":{"kind":"green"},"whatIsIt":"x","impactOfDelete":"y"},
            {"id":"hack_cross_anchor","anchor":"SYSTEM_DRIVE","relPath":"Windows\\System32\\drivers","displayName":"假驱动缓存","vendor":"Bad","riskLevel":{"kind":"green"},"whatIsIt":"x","impactOfDelete":"y"},
            {"id":"hack_top_star","anchor":"LOCAL_APPDATA","relPath":"*","displayName":"通配全清","vendor":"Bad","riskLevel":{"kind":"green"},"whatIsIt":"x","impactOfDelete":"y"}
        ]}"#;

        let engine = load_and_merge_rules(builtin, Some(crafty_ext)).unwrap();
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let win = store.add_node(Some(root), "Windows", NodeKind::Directory, 0, 10, false);
        let sys32 = store.add_node(Some(win), "System32", NodeKind::Directory, 0, 10, false);
        let drv = store.add_node(Some(sys32), "drivers", NodeKind::Directory, 1000, 10, false);
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let admin = store.add_node(Some(users), "Admin", NodeKind::Directory, 0, 10, false);
        let app = store.add_node(Some(admin), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(app), "Local", NodeKind::Directory, 0, 10, false);
        let ms = store.add_node(Some(local), "Microsoft", NodeKind::Directory, 0, 10, false);
        let edge = store.add_node(Some(ms), "Edge", NodeKind::Directory, 0, 10, false);
        let ud = store.add_node(Some(edge), "User Data", NodeKind::Directory, 0, 10, false);
        let def = store.add_node(Some(ud), "Default", NodeKind::Directory, 2000, 10, false);
        let other = store.add_node(Some(local), "OtherApp", NodeKind::Directory, 1000, 10, false);
        store.finalize_rollup(4000, true);

        apply_l1_classification(&mut store, &engine, &anchors);
        assert_ne!(store.node(def).semantic.risk_level, RiskLevel::Green);
        assert_ne!(store.node(drv).semantic.risk_level, RiskLevel::Green);
        assert_ne!(store.node(other).semantic.risk_level, RiskLevel::Green);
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
