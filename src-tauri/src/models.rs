use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum YellowAction {
    GuideOnly,
    SystemCleanTool,
    ConfirmRecycle,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RiskLevel {
    Red,
    RecycleBin,
    Yellow { action: YellowAction },
    Green,
    Unknown,
}

impl RiskLevel {
    pub fn is_green(&self) -> bool {
        matches!(self, RiskLevel::Green)
    }

    pub fn is_red(&self) -> bool {
        matches!(self, RiskLevel::Red)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Directory,
    LargeFile,
    VirtualUnaccounted,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SemanticSource {
    L1Builtin,
    L1Fingerprint,
    L2Registry,
    L2PeSignature,
    L3Ai,
    Unclassified,
    SystemVirtual,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AiAdviceLevel {
    SafeCache,
    CautionData,
    CoreSystem,
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SemanticInfo {
    pub display_name: String,
    pub vendor: Option<String>,
    pub source: SemanticSource,
    pub risk_level: RiskLevel,
    pub what_is_it: String,
    pub impact_of_delete: String,
    pub migration_guide_slug: Option<String>,
    pub is_suspected_residual: bool,
    pub rule_id: Option<String>,
    #[serde(default)]
    pub ai_advice_level: Option<AiAdviceLevel>,
}

impl Default for SemanticInfo {
    fn default() -> Self {
        Self {
            display_name: String::new(),
            vendor: None,
            source: SemanticSource::Unclassified,
            risk_level: RiskLevel::Unknown,
            what_is_it: "暂未收录的冷门或自定义目录。".to_string(),
            impact_of_delete: "删除前建议先点击【打开文件夹自己看看】确认内部文件用途。".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: None,
            ai_advice_level: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiConfigView {
    pub enabled: bool,
    pub is_configured: bool,
    pub provider_preset: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub masked_api_key: String,
    pub timeout_secs: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaveAiConfigInput {
    pub enabled: bool,
    pub provider_preset: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTestResult {
    pub latency_ms: u64,
    pub model_echo: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DriveBrief {
    pub root_path: String,
    pub label: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub recycle_bin_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppContext {
    pub is_elevated: bool,
    pub drives: Vec<DriveBrief>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportBlock {
    pub node_id: u32,
    pub name: String,
    pub display_name: String,
    pub vendor: Option<String>,
    pub kind: NodeKind,
    pub disk_size: u64,
    pub risk_level: RiskLevel,
    pub can_drill_down: bool,
    pub is_reparse_point: bool,
    pub has_migration_guide: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BreadcrumbItem {
    pub node_id: u32,
    pub label: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewportPayload {
    pub focus_node_id: u32,
    pub total_focus_bytes: u64,
    pub breadcrumbs: Vec<BreadcrumbItem>,
    pub blocks: Vec<ViewportBlock>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExtStat {
    pub ext: String,
    pub permille: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeWikiDetail {
    pub node_id: u32,
    pub name: String,
    pub full_path: String,
    pub kind: NodeKind,
    pub disk_size: u64,
    pub used_percent: f64,
    pub file_count: u64,
    pub latest_mtime: i64,
    pub is_reparse_point: bool,
    pub can_drill_down: bool,
    pub semantic: SemanticInfo,
    pub top_exts: Vec<ExtStat>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanCandidateItem {
    pub node_id: u32,
    pub display_name: String,
    pub full_path: String,
    pub disk_size: u64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PrecheckStatus {
    Ready,
    RecycleBinDisabled,
    ExceedsQuotaCanBatch,
    ExceedsQuotaEmptyFirst,
    BlockedByGuard,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrecheckReport {
    pub status: PrecheckStatus,
    pub deduped_items: Vec<CleanCandidateItem>,
    pub total_requested_bytes: u64,
    pub recycle_bin_max_bytes: u64,
    pub recycle_bin_used_bytes: u64,
    pub available_quota_bytes: u64,
    pub planned_batch_bytes: u64,
    pub planned_batch_paths: Vec<String>,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanupBattleReport {
    pub freed_bytes: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_denied_bytes: u64,
    pub moved_items_count: usize,
    pub updated_drives: Vec<DriveBrief>,
    pub skipped_notes: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditRecord {
    pub timestamp_utc: i64,
    pub freed_bytes: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_denied_bytes: u64,
    pub paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressPayload {
    pub scan_id: u64,
    pub scanned_files: u64,
    pub scanned_bytes: u64,
    pub total_used_bytes: u64,
    pub percent: f64,
    pub elapsed_ms: u64,
    pub current_hint_path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScanCompletedPayload {
    pub scan_id: u64,
    pub root_node_id: u32,
    pub total_scanned_bytes: u64,
    pub total_files: u64,
    pub duration_ms: u64,
    pub l1_matched_count: usize,
    pub l1_coverage_percent: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct L2BatchUpdatedItem {
    pub node_id: u32,
    pub display_name: String,
    pub vendor: Option<String>,
    pub risk_level: RiskLevel,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct L2BatchUpdatedPayload {
    pub updated_nodes: Vec<L2BatchUpdatedItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CleanupProgressPayload {
    pub current_index: usize,
    pub total_count: usize,
    pub current_name: String,
    pub freed_bytes_so_far: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_risk_level_json_camel_case_contract() {
        let risk = RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        };
        let json = serde_json::to_string(&risk).expect("serialize");
        assert_eq!(json, r#"{"kind":"yellow","action":"confirmRecycle"}"#);
        let parsed: RiskLevel = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, risk);

        let green_json = serde_json::to_string(&RiskLevel::Green).expect("serialize green");
        assert_eq!(green_json, r#"{"kind":"green"}"#);
    }
}
