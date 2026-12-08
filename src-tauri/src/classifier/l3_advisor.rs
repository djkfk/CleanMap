use serde::{Deserialize, Serialize};

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::models::{NodeKind, RiskLevel};
use crate::store::{NodeId, TreeStore};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedDirFeatures {
    pub masked_rel_path: String,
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
    pub risk_level: RiskLevel,
    pub what_is_it: String,
    pub impact_of_delete: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdvisorError {
    NotEnabledInV1,
    NetworkDisabled,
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

pub fn build_sanitized_features(
    store: &TreeStore,
    id: NodeId,
    anchors: &AnchorMap,
) -> SanitizedDirFeatures {
    let raw_full = store.full_path(id);
    let norm = normalize_win_path(&raw_full);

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
            if norm.starts_with(base) {
                let tail_offset = raw_full.len().min(base.len());
                let raw_tail = &raw_full[tail_offset..];
                let clean_tail = raw_tail.replace('\\', "/");
                masked = Some(format!("{token}{clean_tail}"));
                break;
            }
        }
    }

    let mut masked_rel_path = masked.unwrap_or_else(|| raw_full.replace('\\', "/"));
    if !anchors.user_name.is_empty() {
        masked_rel_path = masked_rel_path.replace(&anchors.user_name, "<USER>");
    }

    let node = store.node(id);
    let child_dir_names = node
        .children
        .iter()
        .copied()
        .filter(|&cid| store.node(cid).kind == NodeKind::Directory)
        .take(15)
        .map(|cid| store.node(cid).name.to_string())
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

    SanitizedDirFeatures {
        masked_rel_path,
        child_dir_names,
        top_extensions,
        pe_company: node.semantic.vendor.clone(),
        pe_product: Some(node.semantic.display_name.clone()),
        days_since_modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::models::NodeKind;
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
}
