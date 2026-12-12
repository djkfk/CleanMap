use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use tauri::{Emitter, State};

use crate::audit;
use crate::classifier::ai_storage::{
    default_ai_storage_dir, load_ai_cache, load_ai_config, normalize_cache_key,
    resolve_effective_api_key_for_target, save_ai_cache, save_ai_config_with_input, to_config_view,
    AiAdviceCache, CachedAiAdvice, StoredAiConfig,
};
use crate::classifier::anchor::AnchorMap;
use crate::classifier::l1_rules::{apply_l1_classification, load_and_merge_rules, RuleEngine};
use crate::classifier::l2_probe::{
    load_uninstall_index, probe_single_node_l2, spawn_l2_background_enrichment,
    UninstallRegistryIndex,
};
use crate::classifier::l3_advisor::{
    apply_l3_safety_clamp, build_sanitized_features, test_openai_connection, AiAdviceResult,
    AiDirectoryAdvisor, OpenAiCompatibleAdvisor, SanitizedDirFeatures,
};
use crate::cleaner::precheck::{
    dedupe_parent_child_paths, precheck_cleanup as run_precheck, precheck_single_yellow,
};
use crate::cleaner::recycle::{
    build_explorer_select_arg, measure_live_path_bytes, recycle_paths_two_phase,
};
use crate::models::{
    AiConfigView, AiConnectionTestResult, AppContext, AuditRecord, CleanCandidateItem,
    CleanupBattleReport, CleanupProgressPayload, ExtStat, NodeKind, NodeWikiDetail, PrecheckReport,
    PrecheckStatus, RiskLevel, SaveAiConfigInput, ScanCompletedPayload, SemanticSource,
    ViewportPayload, YellowAction,
};
use crate::privilege;
use crate::scanner::win32::Win32ParallelScanner;
use crate::scanner::DiskScanner;
use crate::store::viewport::build_semantic_viewport;
use crate::store::{NodeId, TreeStore};

const BUILTIN_RULES_JSON: &str = include_str!("../../rules/builtin_rules.json");

pub struct AppState {
    pub tree: Arc<RwLock<Option<TreeStore>>>,
    pub next_scan_id: Arc<AtomicU64>,
    pub current_scan_id: Arc<AtomicU64>,
    pub active_cancel: Mutex<Option<(u64, Arc<AtomicBool>)>>,
    pub anchors: AnchorMap,
    pub rule_engine: RuleEngine,
    pub uninstall_index: Arc<UninstallRegistryIndex>,
    pub ai_storage_dir: PathBuf,
    pub ai_config: RwLock<StoredAiConfig>,
    pub ai_cache: RwLock<AiAdviceCache>,
}

impl Default for AppState {
    fn default() -> Self {
        let anchors = AnchorMap::resolve_system_anchors();
        let ext_path = std::env::var("LOCALAPPDATA")
            .ok()
            .map(|p| Path::new(&p).join("ClearMap").join("rules_ext.json"));
        let ext_raw = ext_path.and_then(|p| std::fs::read_to_string(p).ok());
        let rule_engine = load_and_merge_rules(BUILTIN_RULES_JSON, ext_raw.as_deref())
            .expect("builtin_rules.json must be valid");
        let uninstall_index = Arc::new(load_uninstall_index());
        let ai_storage_dir = default_ai_storage_dir();
        let ai_config = load_ai_config(&ai_storage_dir);
        let ai_cache = load_ai_cache(&ai_storage_dir);

        Self {
            tree: Arc::new(RwLock::new(None)),
            next_scan_id: Arc::new(AtomicU64::new(1)),
            current_scan_id: Arc::new(AtomicU64::new(0)),
            active_cancel: Mutex::new(None),
            anchors,
            rule_engine,
            uninstall_index,
            ai_storage_dir,
            ai_config: RwLock::new(ai_config),
            ai_cache: RwLock::new(ai_cache),
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StartScanResult {
    pub scan_id: u64,
}

#[tauri::command]
pub fn get_app_context() -> AppContext {
    AppContext {
        is_elevated: privilege::is_process_elevated(),
        drives: privilege::list_fixed_drives_with_recycle(),
    }
}

#[tauri::command]
pub fn request_elevation_restart(app: tauri::AppHandle) -> Result<bool, String> {
    if privilege::is_process_elevated() {
        return Ok(true);
    }
    let relaunched = privilege::try_relaunch_elevated()?;
    if relaunched {
        app.exit(0);
    }
    Ok(relaunched)
}

#[tauri::command]
pub fn start_scan(
    root_path: String,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<StartScanResult, String> {
    let scan_id = state.next_scan_id.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = state.active_cancel.lock();
        if let Some((_, old_cancel)) = active.take() {
            old_cancel.store(true, Ordering::Relaxed);
        }
        *active = Some((scan_id, Arc::clone(&cancel)));
    }

    let app_handle = app.clone();
    let app_state = Arc::clone(state.inner());
    std::thread::spawn(move || {
        let start = Instant::now();
        let scanner = Win32ParallelScanner {
            scan_id,
            ..Default::default()
        };
        let app_for_progress = app_handle.clone();
        let res = scanner.scan(
            &root_path,
            Arc::clone(&cancel),
            Box::new(move |payload| {
                let _ = app_for_progress.emit("scan:progress", payload);
            }),
        );

        if let Ok(mut tree) = res {
            let l1_matched_count =
                apply_l1_classification(&mut tree, &app_state.rule_engine, &app_state.anchors);

            if app_state.ai_config.read().enabled {
                let cache = app_state.ai_cache.read();
                if !cache.entries.is_empty() {
                    let _ = apply_cached_ai_enrichment(&mut tree, &app_state.anchors, &cache);
                }
            }

            let root_node_id = tree.root_id();
            let total_scanned_bytes = tree.node(root_node_id).total_disk_size;
            let total_files = tree.node(root_node_id).file_count;

            let matched_bytes: u64 = tree
                .nodes()
                .iter()
                .filter(|n| {
                    n.id != root_node_id
                        && n.parent == Some(root_node_id)
                        && n.semantic.source != crate::models::SemanticSource::Unclassified
                })
                .map(|n| n.total_disk_size)
                .sum();
            let l1_coverage_percent = if total_scanned_bytes > 0 {
                (((matched_bytes as f64 / total_scanned_bytes as f64) * 100.0).round() as u32)
                    .min(100)
            } else {
                100
            };

            {
                let mut tree_lock = app_state.tree.write();
                *tree_lock = Some(tree);
                app_state.current_scan_id.store(scan_id, Ordering::SeqCst);
            }

            let _ = app_handle.emit(
                "scan:completed",
                ScanCompletedPayload {
                    scan_id,
                    root_node_id,
                    total_scanned_bytes,
                    total_files,
                    duration_ms: start.elapsed().as_millis() as u64,
                    l1_matched_count,
                    l1_coverage_percent,
                },
            );

            // 启动后台低优 L2 签名探测
            let app_for_l2 = app_handle.clone();
            spawn_l2_background_enrichment(
                Arc::clone(&app_state.tree),
                scan_id,
                Arc::clone(&app_state.next_scan_id),
                Arc::clone(&app_state.uninstall_index),
                app_state.anchors.clone(),
                move |batch| {
                    let _ = app_for_l2.emit("l2:batch_updated", batch);
                },
            );
        }
    });

    Ok(StartScanResult { scan_id })
}

#[tauri::command]
pub fn cancel_scan(scan_id: u64, state: State<'_, Arc<AppState>>) {
    let active = state.active_cancel.lock();
    if let Some((cur_id, cancel)) = active.as_ref() {
        if *cur_id == scan_id || scan_id == 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
pub fn precheck_cleanup(
    node_ids: Vec<NodeId>,
    state: State<'_, Arc<AppState>>,
) -> Result<PrecheckReport, String> {
    let guard = state.tree.read();
    let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
    run_precheck(store, &node_ids, &state.anchors).map_err(|e| e.to_string())
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub fn execute_recycle_cleanup(
    node_ids: Vec<NodeId>,
    batch_limit_bytes: Option<u64>,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<CleanupBattleReport, String> {
    let report = {
        let guard = state.tree.read();
        let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
        run_precheck(store, &node_ids, &state.anchors).map_err(|e| e.to_string())?
    };

    match report.status {
        PrecheckStatus::RecycleBinDisabled | PrecheckStatus::BlockedByGuard => {
            return Err(report.message);
        }
        PrecheckStatus::ExceedsQuotaEmptyFirst => {
            return Err(report.message);
        }
        PrecheckStatus::ExceedsQuotaCanBatch if batch_limit_bytes.is_none() => {
            return Err(report.message);
        }
        _ => {}
    }

    let target_paths = report.planned_batch_paths;
    if target_paths.is_empty() {
        return Err("没有可安全移入回收站的目标路径".to_string());
    }

    let app_for_progress = app.clone();
    let outcome = recycle_paths_two_phase(&target_paths, &state.anchors, |idx, total, name, freed| {
        let _ = app_for_progress.emit(
            "cleanup:progress",
            CleanupProgressPayload {
                current_index: idx,
                total_count: total,
                current_name: name.to_string(),
                freed_bytes_so_far: freed,
            },
        );
    })
    .map_err(|e| e.to_string())?;

    // 局部守恒刷新内存树（对已操作节点重测剩余真实大小并更新 $Recycle.Bin）
    {
        let mut guard = state.tree.write();
        if let Some(store) = guard.as_mut() {
            for item in &report.deduped_items {
                if item.node_id < store.len() as u32 {
                    let p = store.full_path(item.node_id);
                    let remaining = measure_live_path_bytes(Path::new(&p));
                    store.apply_recycle_delta(item.node_id, remaining);
                }
            }
        }
    }

    let record = AuditRecord {
        timestamp_utc: now_unix_secs(),
        freed_bytes: outcome.freed_bytes,
        skipped_locked_bytes: outcome.skipped_locked_bytes,
        skipped_denied_bytes: outcome.skipped_denied_bytes,
        paths: target_paths,
    };
    let _ = audit::append_audit_record(&audit::default_audit_log_dir(), &record);

    Ok(CleanupBattleReport {
        freed_bytes: outcome.freed_bytes,
        skipped_locked_bytes: outcome.skipped_locked_bytes,
        skipped_denied_bytes: outcome.skipped_denied_bytes,
        moved_items_count: outcome.moved_items_count,
        updated_drives: privilege::list_fixed_drives_with_recycle(),
        skipped_notes: outcome.skipped_notes,
    })
}

#[tauri::command]
pub fn recycle_single_yellow_node(
    node_id: NodeId,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<CleanupBattleReport, String> {
    let target_path = {
        let guard = state.tree.read();
        let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
        precheck_single_yellow(store, node_id, &state.anchors).map_err(|e| e.to_string())?
    };

    let app_for_progress = app.clone();
    let outcome = recycle_paths_two_phase(
        std::slice::from_ref(&target_path),
        &state.anchors,
        |idx, total, name, freed| {
            let _ = app_for_progress.emit(
                "cleanup:progress",
                CleanupProgressPayload {
                    current_index: idx,
                    total_count: total,
                    current_name: name.to_string(),
                    freed_bytes_so_far: freed,
                },
            );
        },
    )
    .map_err(|e| e.to_string())?;

    {
        let mut guard = state.tree.write();
        if let Some(store) = guard.as_mut() {
            let remaining = measure_live_path_bytes(Path::new(&target_path));
            store.apply_recycle_delta(node_id, remaining);
        }
    }

    let record = AuditRecord {
        timestamp_utc: now_unix_secs(),
        freed_bytes: outcome.freed_bytes,
        skipped_locked_bytes: outcome.skipped_locked_bytes,
        skipped_denied_bytes: outcome.skipped_denied_bytes,
        paths: vec![target_path],
    };
    let _ = audit::append_audit_record(&audit::default_audit_log_dir(), &record);

    Ok(CleanupBattleReport {
        freed_bytes: outcome.freed_bytes,
        skipped_locked_bytes: outcome.skipped_locked_bytes,
        skipped_denied_bytes: outcome.skipped_denied_bytes,
        moved_items_count: outcome.moved_items_count,
        updated_drives: privilege::list_fixed_drives_with_recycle(),
        skipped_notes: outcome.skipped_notes,
    })
}

#[tauri::command]
pub fn open_in_explorer(node_id: NodeId, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let full_path = {
        let guard = state.tree.read();
        let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
        let node = store
            .get(node_id)
            .ok_or_else(|| "目标节点不存在或已失效".to_string())?;
        if node.kind == NodeKind::VirtualUnaccounted {
            return Err("虚拟汇总节点无对应物理文件夹".to_string());
        }
        store.full_path(node_id)
    };

    let arg = build_explorer_select_arg(&full_path).map_err(|e| e.to_string())?;
    Command::new("explorer.exe")
        .raw_arg(arg)
        .spawn()
        .map_err(|e| format!("无法打开资源管理器: {e}"))?;
    Ok(())
}

#[tauri::command]
pub fn open_system_tool(kind: String) -> Result<(), String> {
    match kind.as_str() {
        "recycle_bin" => {
            Command::new("explorer.exe")
                .arg("shell:RecycleBinFolder")
                .spawn()
                .map_err(|e| format!("无法打开系统回收站: {e}"))?;
            Ok(())
        }
        "disk_cleanup" => {
            Command::new("cleanmgr.exe")
                .args(["/d", "C"])
                .spawn()
                .map_err(|e| format!("无法打开 Windows 磁盘清理工具: {e}"))?;
            Ok(())
        }
        _ => Err(format!("未知的系统工具类型: {kind}")),
    }
}

#[tauri::command]
pub fn get_cleanup_history(limit: usize) -> Vec<AuditRecord> {
    audit::read_audit_records(&audit::default_audit_log_dir(), limit)
}

#[tauri::command]
pub fn get_treemap_viewport(
    focus_node_id: NodeId,
    state: State<'_, Arc<AppState>>,
) -> Result<ViewportPayload, String> {
    let guard = state.tree.read();
    let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
    Ok(build_semantic_viewport(store, focus_node_id))
}

fn build_node_wiki_detail(store: &TreeStore, node_id: NodeId) -> NodeWikiDetail {
    let n = store.node(node_id);
    let root_bytes = store.node(store.root_id()).total_disk_size.max(1);
    let used_percent = ((n.total_disk_size as f64 / root_bytes as f64) * 100.0 * 10.0).round() / 10.0;

    let top_exts = n
        .top_exts
        .iter()
        .filter(|(eid, pct)| *eid != 0 && *pct > 0)
        .map(|(eid, pct)| ExtStat {
            ext: store.ext_name(*eid).to_string(),
            permille: *pct,
        })
        .collect();

    let mut semantic = n.semantic.clone();
    if semantic.display_name.is_empty() {
        semantic.display_name = n.name.to_string();
    }

    NodeWikiDetail {
        node_id,
        name: n.name.to_string(),
        full_path: store.full_path(node_id),
        kind: n.kind,
        disk_size: n.total_disk_size,
        used_percent,
        file_count: n.file_count,
        latest_mtime: n.latest_mtime,
        is_reparse_point: n.is_reparse_point,
        can_drill_down: n.kind == NodeKind::Directory && !n.children.is_empty(),
        semantic,
        top_exts,
    }
}

#[tauri::command]
pub fn get_node_detail(
    node_id: NodeId,
    state: State<'_, Arc<AppState>>,
) -> Result<NodeWikiDetail, String> {
    let need_lazy_l2 = {
        let guard = state.tree.read();
        let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
        if (node_id as usize) >= store.len() {
            return Err("节点不存在".to_string());
        }
        let n = store.node(node_id);
        n.id != store.root_id()
            && n.kind == NodeKind::Directory
            && n.semantic.source == SemanticSource::Unclassified
    };

    if need_lazy_l2 {
        let mut guard = state.tree.write();
        if let Some(store) = guard.as_mut() {
            let _ = probe_single_node_l2(store, node_id, &state.uninstall_index, &state.anchors);
        }
    }

    let guard = state.tree.read();
    let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
    Ok(build_node_wiki_detail(store, node_id))
}

#[tauri::command]
pub fn get_all_green_candidates(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<CleanCandidateItem>, String> {
    let guard = state.tree.read();
    let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;

    let raw: Vec<(NodeId, String, u64)> = store
        .nodes()
        .iter()
        .filter(|n| {
            n.id != store.root_id()
                && n.semantic.risk_level.is_green()
                && n.total_disk_size > 0
                && !n.is_reparse_point
        })
        .map(|n| (n.id, store.full_path(n.id), n.total_disk_size))
        .collect();

    let deduped = dedupe_parent_child_paths(&raw);
    let mut items: Vec<CleanCandidateItem> = deduped
        .into_iter()
        .map(|(node_id, full_path, disk_size)| {
            let n = store.node(node_id);
            let display_name = if n.semantic.display_name.is_empty() {
                n.name.to_string()
            } else {
                n.semantic.display_name.clone()
            };
            CleanCandidateItem {
                node_id,
                display_name,
                full_path,
                disk_size,
            }
        })
        .collect();

    items.sort_by(|a, b| b.disk_size.cmp(&a.disk_size));
    Ok(items)
}

pub fn apply_cached_ai_enrichment(
    store: &mut TreeStore,
    anchors: &AnchorMap,
    cache: &AiAdviceCache,
) -> usize {
    if cache.entries.is_empty() {
        return 0;
    }
    let root_id = store.root_id();
    let candidate_ids: Vec<NodeId> = store
        .nodes()
        .iter()
        .filter(|n| {
            n.id != root_id
                && n.kind == NodeKind::Directory
                && n.semantic.source == SemanticSource::Unclassified
                && n.semantic.risk_level == RiskLevel::Unknown
        })
        .map(|n| n.id)
        .collect();

    let mut applied = 0usize;
    for id in candidate_ids {
        let features = build_sanitized_features(store, id, anchors);
        let key = normalize_cache_key(&features.masked_rel_path);
        if let Some(cached) = cache.entries.get(&key) {
            let advice = AiAdviceResult {
                display_name: cached.display_name.clone(),
                vendor: cached.vendor.clone(),
                advice_level: cached.advice_level,
                what_is_it: cached.what_is_it.clone(),
                impact_of_delete: cached.impact_of_delete.clone(),
            };
            let clamped = apply_l3_safety_clamp(store, id, anchors, &advice);
            store.node_mut(id).semantic = clamped;
            applied += 1;
        }
    }
    applied
}

pub fn commit_ai_advice_to_tree(
    tree_lock: &RwLock<Option<TreeStore>>,
    expected_scan_id: u64,
    current_scan_id: &AtomicU64,
    node_id: NodeId,
    expected_path: &str,
    anchors: &AnchorMap,
    advice: &AiAdviceResult,
) -> Option<NodeWikiDetail> {
    let mut guard = tree_lock.write();
    if current_scan_id.load(Ordering::SeqCst) != expected_scan_id {
        return None;
    }
    let store = guard.as_mut()?;
    let node = store.get(node_id)?;
    if node.kind != NodeKind::Directory || store.full_path(node_id) != expected_path {
        return None;
    }
    let clamped = apply_l3_safety_clamp(store, node_id, anchors, advice);
    store.node_mut(node_id).semantic = clamped;
    Some(build_node_wiki_detail(store, node_id))
}

#[tauri::command]
pub fn get_ai_config(state: State<'_, Arc<AppState>>) -> Result<AiConfigView, String> {
    let cfg = state.ai_config.read();
    Ok(to_config_view(&cfg))
}

#[tauri::command]
pub fn save_ai_config(
    input: SaveAiConfigInput,
    state: State<'_, Arc<AppState>>,
) -> Result<AiConfigView, String> {
    let mut cfg = state.ai_config.write();
    let updated = save_ai_config_with_input(&state.ai_storage_dir, &cfg, &input)?;
    let view = to_config_view(&updated);
    *cfg = updated;
    Ok(view)
}

#[tauri::command]
pub async fn test_ai_connection(
    input: SaveAiConfigInput,
    state: State<'_, Arc<AppState>>,
) -> Result<AiConnectionTestResult, String> {
    let base_url = input.base_url.trim().to_string();
    let model = input.model.trim().to_string();
    let preset = input.provider_preset.trim().to_ascii_lowercase();
    if base_url.is_empty() || model.is_empty() {
        return Err("请先填写大模型接口地址 (Base URL) 与模型名称 (Model)".to_string());
    }
    if input
        .api_key
        .as_deref()
        .map(|k| k.chars().any(char::is_control))
        .unwrap_or(false)
    {
        return Err("API Key 包含非法控制字符或换行符".to_string());
    }

    let (effective_key, timeout_secs) = {
        let stored = state.ai_config.read();
        let key = resolve_effective_api_key_for_target(
            &stored,
            &preset,
            &base_url,
            input.api_key.as_deref(),
        );
        let timeout = input
            .timeout_secs
            .unwrap_or(stored.timeout_secs)
            .clamp(5, 120);
        (key, timeout)
    };
    if !matches!(preset.as_str(), "ollama" | "custom") && effective_key.is_none() {
        return Err("当前服务商需要填写有效的 API Key 后才能测试连接".to_string());
    }

    tauri::async_runtime::spawn_blocking(move || {
        test_openai_connection(&base_url, &model, effective_key.as_deref(), timeout_secs)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("后台测试任务异常中断: {e}"))?
}

#[tauri::command]
pub fn get_node_sanitized_features(
    node_id: NodeId,
    state: State<'_, Arc<AppState>>,
) -> Result<SanitizedDirFeatures, String> {
    let guard = state.tree.read();
    let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
    let node = store
        .get(node_id)
        .ok_or_else(|| "目标节点不存在或已失效".to_string())?;
    if node.kind != NodeKind::Directory {
        return Err("仅支持对真实文件夹提取脱敏结构特征".to_string());
    }
    Ok(build_sanitized_features(store, node_id, &state.anchors))
}

#[tauri::command]
pub async fn analyze_node_with_ai(
    node_id: NodeId,
    force_refresh: bool,
    state: State<'_, Arc<AppState>>,
) -> Result<NodeWikiDetail, String> {
    let (stored_cfg, cfg_view, effective_key) = {
        let cfg = state.ai_config.read();
        let view = to_config_view(&cfg);
        let key = resolve_effective_api_key_for_target(
            &cfg,
            &cfg.provider_preset,
            &cfg.base_url,
            None,
        );
        (cfg.clone(), view, key)
    };

    if !stored_cfg.enabled {
        return Err("AI 目录顾问已关闭，请在顶部【AI 设置】中开启后再试".to_string());
    }
    if !cfg_view.is_configured {
        return Err("尚未完成大模型接口配置，请先在顶部【AI 设置】中填写接口与模型".to_string());
    }

    let (expected_scan_id, full_path, features) = {
        let guard = state.tree.read();
        let store = guard.as_ref().ok_or_else(|| "尚未完成磁盘扫描".to_string())?;
        let node = store
            .get(node_id)
            .ok_or_else(|| "目标节点不存在或已失效".to_string())?;
        if node.id == store.root_id() || node.kind != NodeKind::Directory {
            return Err("仅支持对真实子文件夹执行 AI 深度分析".to_string());
        }
        if matches!(
            node.semantic.source,
            SemanticSource::L1Builtin
                | SemanticSource::L1Fingerprint
                | SemanticSource::SystemVirtual
        ) || matches!(
            node.semantic.risk_level,
            RiskLevel::Red
                | RiskLevel::RecycleBin
                | RiskLevel::Yellow {
                    action: YellowAction::GuideOnly | YellowAction::SystemCleanTool
                }
        ) {
            return Err("该目录已有系统权威规则定性或处于保护状态，无需 AI 重复分析".to_string());
        }
        let scan_id = state.current_scan_id.load(Ordering::SeqCst);
        let full = store.full_path(node_id);
        let feat = build_sanitized_features(store, node_id, &state.anchors);
        (scan_id, full, feat)
    };

    let cache_key = normalize_cache_key(&features.masked_rel_path);
    if !force_refresh {
        let cached_opt = state.ai_cache.read().entries.get(&cache_key).cloned();
        if let Some(cached) = cached_opt {
            let advice = AiAdviceResult {
                display_name: cached.display_name,
                vendor: cached.vendor,
                advice_level: cached.advice_level,
                what_is_it: cached.what_is_it,
                impact_of_delete: cached.impact_of_delete,
            };
            return commit_ai_advice_to_tree(
                &state.tree,
                expected_scan_id,
                &state.current_scan_id,
                node_id,
                &full_path,
                &state.anchors,
                &advice,
            )
            .ok_or_else(|| "扫描结果已刷新，分析结论已缓存，请重新选中目录查看".to_string());
        }
    }

    let base_url = stored_cfg.base_url.clone();
    let model = stored_cfg.model.clone();
    let timeout_secs = stored_cfg.timeout_secs;
    let features_for_req = features.clone();

    let advice = tauri::async_runtime::spawn_blocking(move || {
        let advisor = OpenAiCompatibleAdvisor::new(base_url, model, effective_key, timeout_secs);
        advisor.analyze(features_for_req).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("AI 分析后台任务异常中断: {e}"))??;

    {
        let mut cache = state.ai_cache.write();
        cache.entries.insert(
            cache_key,
            CachedAiAdvice {
                display_name: advice.display_name.clone(),
                vendor: advice.vendor.clone(),
                advice_level: advice.advice_level,
                what_is_it: advice.what_is_it.clone(),
                impact_of_delete: advice.impact_of_delete.clone(),
                model: stored_cfg.model.clone(),
                updated_at_utc: now_unix_secs(),
            },
        );
        let _ = save_ai_cache(&state.ai_storage_dir, &mut cache);
    }

    commit_ai_advice_to_tree(
        &state.tree,
        expected_scan_id,
        &state.current_scan_id,
        node_id,
        &full_path,
        &state.anchors,
        &advice,
    )
    .ok_or_else(|| "扫描结果已刷新，本次 AI 分析结果已缓存，重新扫描或再次点击将直接命中".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::ai_storage::{normalize_cache_key, AiAdviceCache, CachedAiAdvice};
    use crate::classifier::anchor::AnchorMap;
    use crate::classifier::l3_advisor::AiAdviceResult;
    use crate::models::{AiAdviceLevel, NodeKind, RiskLevel, SemanticInfo, SemanticSource, YellowAction};
    use crate::store::TreeStore;

    #[test]
    fn test_scan_cache_enrichment_fills_unclassified_and_skips_l1_and_red() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let admin = store.add_node(Some(users), "Admin", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(admin), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let unknown_dir = store.add_node(Some(local), "MysteryCache", NodeKind::Directory, 0, 10, false);
        let l1_red = store.add_node(Some(local), "ProtectedL1", NodeKind::Directory, 0, 10, false);
        store.record_small_file(unknown_dir, "tmp", 1024, 10);
        store.record_small_file(l1_red, "db", 2048, 10);
        store.finalize_rollup(3072, true);

        store.node_mut(l1_red).semantic = SemanticInfo {
            display_name: "核心红区".to_string(),
            vendor: Some("Sys".to_string()),
            source: SemanticSource::L1Builtin,
            risk_level: RiskLevel::Red,
            what_is_it: "系统保护".to_string(),
            impact_of_delete: "不可删".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: Some("sys_red".to_string()),
            ai_advice_level: None,
        };

        let mut cache = AiAdviceCache::default();
        cache.entries.insert(
            normalize_cache_key("%LOCALAPPDATA%/MysteryCache"),
            CachedAiAdvice {
                display_name: "神秘缓存".to_string(),
                vendor: Some("Mystery".to_string()),
                advice_level: AiAdviceLevel::SafeCache,
                what_is_it: "缓存目录".to_string(),
                impact_of_delete: "删除可重建".to_string(),
                model: "deepseek-chat".to_string(),
                updated_at_utc: 1_700_000_000,
            },
        );
        cache.entries.insert(
            normalize_cache_key("%LOCALAPPDATA%/ProtectedL1"),
            CachedAiAdvice {
                display_name: "误缓存的红区".to_string(),
                vendor: None,
                advice_level: AiAdviceLevel::SafeCache,
                what_is_it: "尝试覆盖".to_string(),
                impact_of_delete: "尝试降级".to_string(),
                model: "deepseek-chat".to_string(),
                updated_at_utc: 1_700_000_000,
            },
        );

        let filled = apply_cached_ai_enrichment(&mut store, &anchors, &cache);
        assert_eq!(filled, 1);
        assert_eq!(store.node(unknown_dir).semantic.source, SemanticSource::L3Ai);
        assert_eq!(
            store.node(unknown_dir).semantic.risk_level,
            RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle
            }
        );
        // L1 Red 节点绝不被缓存覆盖
        assert_eq!(store.node(l1_red).semantic.source, SemanticSource::L1Builtin);
        assert_eq!(store.node(l1_red).semantic.risk_level, RiskLevel::Red);
    }

    #[test]
    fn test_commit_ai_advice_skips_stale_scan_id_without_corrupting_new_tree() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let dir = store.add_node(Some(root), "NewScanDir", NodeKind::Directory, 0, 10, false);
        store.record_small_file(dir, "tmp", 1024, 10);
        store.finalize_rollup(1024, true);

        let tree_lock = RwLock::new(Some(store));
        let current_scan_id = AtomicU64::new(2);
        let advice = AiAdviceResult {
            display_name: "旧扫描分析结果".to_string(),
            vendor: None,
            advice_level: AiAdviceLevel::SafeCache,
            what_is_it: "缓存".to_string(),
            impact_of_delete: "可删".to_string(),
        };

        // 传入旧的 scan_id = 1，必须拒绝写回
        let stale = commit_ai_advice_to_tree(
            &tree_lock,
            1,
            &current_scan_id,
            dir,
            r"C:\NewScanDir",
            &anchors,
            &advice,
        );
        assert!(stale.is_none());
        assert_eq!(
            tree_lock.read().as_ref().unwrap().node(dir).semantic.source,
            SemanticSource::Unclassified
        );

        // 传入匹配的 scan_id = 2 且路径一致，正常写回并返回最新详情
        let fresh = commit_ai_advice_to_tree(
            &tree_lock,
            2,
            &current_scan_id,
            dir,
            r"C:\NewScanDir",
            &anchors,
            &advice,
        );
        let detail = fresh.expect("fresh scan_id should commit");
        assert_eq!(detail.semantic.source, SemanticSource::L3Ai);
        assert_eq!(detail.semantic.display_name, "旧扫描分析结果");
    }
}
