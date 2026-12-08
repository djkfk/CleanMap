use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use tauri::{Emitter, State};

use crate::audit;
use crate::classifier::anchor::AnchorMap;
use crate::classifier::l1_rules::{apply_l1_classification, load_and_merge_rules, RuleEngine};
use crate::classifier::l2_probe::{
    load_uninstall_index, probe_single_node_l2, spawn_l2_background_enrichment,
    UninstallRegistryIndex,
};
use crate::cleaner::precheck::{dedupe_parent_child_paths, precheck_cleanup as run_precheck};
use crate::cleaner::recycle::{
    build_explorer_select_arg, measure_live_path_bytes, recycle_paths_two_phase,
};
use crate::models::{
    AppContext, AuditRecord, CleanCandidateItem, CleanupBattleReport, CleanupProgressPayload,
    ExtStat, NodeKind, NodeWikiDetail, PrecheckReport, PrecheckStatus, RiskLevel,
    ScanCompletedPayload, SemanticSource, ViewportPayload, YellowAction,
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
    pub active_cancel: Mutex<Option<(u64, Arc<AtomicBool>)>>,
    pub anchors: AnchorMap,
    pub rule_engine: RuleEngine,
    pub uninstall_index: Arc<UninstallRegistryIndex>,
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

        Self {
            tree: Arc::new(RwLock::new(None)),
            next_scan_id: Arc::new(AtomicU64::new(1)),
            active_cancel: Mutex::new(None),
            anchors,
            rule_engine,
            uninstall_index,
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
        let node = store.node(node_id);
        if node.kind == NodeKind::VirtualUnaccounted {
            return Err("虚拟汇总节点不可操作".to_string());
        }
        match node.semantic.risk_level {
            RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            } => {}
            _ => return Err("仅限已通过二次确认的高谨慎单项可执行此操作".to_string()),
        }
        store.full_path(node_id)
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
        if store.node(node_id).kind == NodeKind::VirtualUnaccounted {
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

    Ok(NodeWikiDetail {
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
    })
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
