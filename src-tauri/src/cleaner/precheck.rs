use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::cleaner::guard::{assert_not_hardcoded_forbidden, assert_not_reparse_point_live};
use crate::cleaner::recycle::measure_live_path_bytes;
use crate::models::{CleanCandidateItem, NodeKind, PrecheckReport, PrecheckStatus, RiskLevel, YellowAction};
use crate::privilege::{query_recycle_bin_bytes, to_wide_null};
use crate::store::{NodeId, TreeStore};

const MIN_BATCHABLE_QUOTA_BYTES: u64 = 500 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CleanerError {
    NonGreenInCart(NodeId),
    NodeNotFound(NodeId),
    EmptySelection,
    GuardBlocked(String),
    RecycleFailed(String),
}

impl std::fmt::Display for CleanerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CleanerError::NonGreenInCart(id) => {
                write!(f, "购物车安全隔离拦截：节点 #{id} 不属于纯绿安全缓存")
            }
            CleanerError::NodeNotFound(id) => write!(f, "节点 #{id} 不存在或已失效，请重新扫描"),
            CleanerError::EmptySelection => write!(f, "待清理清单为空"),
            CleanerError::GuardBlocked(msg) => write!(f, "{msg}"),
            CleanerError::RecycleFailed(msg) => write!(f, "回收站操作失败: {msg}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecycleQuotaInfo {
    pub nuke_on_delete: bool,
    pub max_capacity_bytes: u64,
    pub used_bytes: u64,
    pub drive_free_bytes: u64,
}

fn read_reg_dword(hkey: HKEY, name: &str) -> Option<u32> {
    let name_w = to_wide_null(name);
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let mut ty = 0u32;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty as *mut u32 as *mut _),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok()
    };
    if ok && ty == REG_DWORD.0 {
        Some(val)
    } else {
        None
    }
}

pub fn query_volume_recycle_quota(drive_root: &str) -> RecycleQuotaInfo {
    let norm_drive = if drive_root.len() >= 2 && drive_root.as_bytes()[1] == b':' {
        format!("{}\\", &drive_root[..2])
    } else {
        "C:\\".to_string()
    };
    let root_w = to_wide_null(&norm_drive);

    let mut total_bytes = 0u64;
    let mut free_bytes = 0u64;
    unsafe {
        let _ = GetDiskFreeSpaceExW(
            PCWSTR(root_w.as_ptr()),
            None,
            Some(&mut total_bytes),
            Some(&mut free_bytes),
        );
    }

    let used_bytes = query_recycle_bin_bytes(&norm_drive);
    let mut nuke_on_delete = false;
    let mut max_capacity_bytes = (total_bytes / 10).min(15 * 1024 * 1024 * 1024);

    let mut vol_buf = [0u16; 128];
    let got_vol = unsafe {
        GetVolumeNameForVolumeMountPointW(PCWSTR(root_w.as_ptr()), &mut vol_buf).is_ok()
    };
    if got_vol {
        let end = vol_buf.iter().position(|&c| c == 0).unwrap_or(vol_buf.len());
        let vol_str = String::from_utf16_lossy(&vol_buf[..end]);
        if let (Some(l), Some(r)) = (vol_str.find('{'), vol_str.find('}')) {
            let guid = &vol_str[l..=r];
            let subkey = format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"
            );
            let subkey_w = to_wide_null(&subkey);
            let mut hkey = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    0,
                    KEY_READ,
                    &mut hkey,
                )
            }
            .is_ok()
            {
                if let Some(nuke) = read_reg_dword(hkey, "NukeOnDelete") {
                    nuke_on_delete = nuke != 0;
                }
                if let Some(max_mb) = read_reg_dword(hkey, "MaxCapacity") {
                    if max_mb > 0 {
                        max_capacity_bytes = (max_mb as u64) * 1024 * 1024;
                    }
                }
                unsafe {
                    let _ = RegCloseKey(hkey);
                }
            }
        }
    }

    RecycleQuotaInfo {
        nuke_on_delete,
        max_capacity_bytes,
        used_bytes,
        drive_free_bytes: free_bytes,
    }
}

pub fn dedupe_parent_child_paths(items: &[(NodeId, String, u64)]) -> Vec<(NodeId, String, u64)> {
    let mut sorted: Vec<(NodeId, String, String, u64)> = items
        .iter()
        .map(|(id, p, sz)| (*id, p.clone(), normalize_win_path(p), *sz))
        .collect();
    sorted.sort_by(|a, b| a.2.len().cmp(&b.2.len()).then_with(|| a.2.cmp(&b.2)));

    let mut kept: Vec<(NodeId, String, String, u64)> = Vec::new();
    for item in sorted {
        let covered = kept.iter().any(|k| {
            item.2 == k.2
                || (item.2.starts_with(&k.2)
                    && item.2.as_bytes().get(k.2.len()) == Some(&b'\\'))
        });
        if !covered {
            kept.push(item);
        }
    }

    kept.into_iter()
        .map(|(id, raw, _, sz)| (id, raw, sz))
        .collect()
}

fn collect_batch_within_limit(
    store: &TreeStore,
    node_ids: &[NodeId],
    limit_bytes: u64,
    anchors: &AnchorMap,
) -> (u64, Vec<String>) {
    let mut acc_bytes = 0u64;
    let mut paths = Vec::new();
    let mut queue: Vec<NodeId> = node_ids.to_vec();

    while let Some(id) = queue.first().copied() {
        queue.remove(0);
        let Some(node) = store.get(id) else {
            continue;
        };
        let sz = node.total_disk_size;
        if sz == 0 {
            continue;
        }
        let full_path = store.full_path(id);
        if assert_not_hardcoded_forbidden(&full_path, anchors).is_err() {
            continue;
        }

        if acc_bytes.saturating_add(sz) <= limit_bytes {
            acc_bytes = acc_bytes.saturating_add(sz);
            paths.push(full_path);
        } else if node.kind == NodeKind::Directory {
            if !node.children.is_empty() {
                for &cid in &node.children {
                    queue.push(cid);
                }
            }
            // 若该目录无树子节点或包含聚合的 <1MB 小文件，补充枚举磁盘直属一级文件贪心装批
            if let Ok(rd) = std::fs::read_dir(&full_path) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    let p_str = p.to_string_lossy().to_string();
                    if assert_not_hardcoded_forbidden(&p_str, anchors).is_err()
                        || assert_not_reparse_point_live(&p_str).is_err()
                    {
                        continue;
                    }
                    if p.is_file() {
                        let fsz = measure_live_path_bytes(&p);
                        if fsz > 0 && acc_bytes.saturating_add(fsz) <= limit_bytes {
                            acc_bytes = acc_bytes.saturating_add(fsz);
                            paths.push(p_str);
                        }
                    }
                }
            }
        }
    }

    (acc_bytes, paths)
}

pub fn precheck_single_yellow(
    store: &TreeStore,
    node_id: NodeId,
    anchors: &AnchorMap,
) -> Result<String, CleanerError> {
    let drive_root = store.full_path(store.root_id());
    let quota = query_volume_recycle_quota(&drive_root);
    precheck_single_yellow_with_quota(store, node_id, anchors, &quota)
}

pub fn precheck_single_yellow_with_quota(
    store: &TreeStore,
    node_id: NodeId,
    anchors: &AnchorMap,
    quota: &RecycleQuotaInfo,
) -> Result<String, CleanerError> {
    let node = store.get(node_id).ok_or(CleanerError::NodeNotFound(node_id))?;
    if node.kind == NodeKind::VirtualUnaccounted {
        return Err(CleanerError::GuardBlocked("虚拟汇总节点不可操作".to_string()));
    }
    match node.semantic.risk_level {
        RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        } => {}
        _ => {
            return Err(CleanerError::GuardBlocked(
                "仅限已通过二次确认的高谨慎单项可执行此操作".to_string(),
            ))
        }
    }
    let full = store.full_path(node_id);
    let resolved = assert_not_hardcoded_forbidden(&full, anchors)
        .map_err(|e| CleanerError::GuardBlocked(e.to_string()))?;

    if quota.nuke_on_delete {
        return Err(CleanerError::GuardBlocked(
            "检测到当前分区已关闭系统回收站保护 (NukeOnDelete=1)，已拦截移入操作以防永久删除。".to_string(),
        ));
    }

    let raw_available = quota.max_capacity_bytes.saturating_sub(quota.used_bytes);
    let safe_available = ((raw_available as f64) * 0.9) as u64;
    if node.total_disk_size > safe_available {
        return Err(CleanerError::GuardBlocked(
            "目标体积超出当前分区回收站剩余安全配额，请先打开桌面【回收站】清空旧垃圾后再操作。".to_string(),
        ));
    }

    Ok(resolved)
}

pub fn precheck_cleanup(
    store: &TreeStore,
    node_ids: &[NodeId],
    anchors: &AnchorMap,
) -> Result<PrecheckReport, CleanerError> {
    let drive_root = store.full_path(store.root_id());
    let quota = query_volume_recycle_quota(&drive_root);
    precheck_cleanup_with_quota(store, node_ids, anchors, &quota)
}

pub fn precheck_cleanup_with_quota(
    store: &TreeStore,
    node_ids: &[NodeId],
    anchors: &AnchorMap,
    quota: &RecycleQuotaInfo,
) -> Result<PrecheckReport, CleanerError> {
    if node_ids.is_empty() {
        return Err(CleanerError::EmptySelection);
    }

    let mut raw_items = Vec::with_capacity(node_ids.len());
    for &id in node_ids {
        let node = store.get(id).ok_or(CleanerError::NodeNotFound(id))?;
        if !node.semantic.risk_level.is_green() {
            return Err(CleanerError::NonGreenInCart(id));
        }
        let full = store.full_path(id);
        if let Err(err) = assert_not_hardcoded_forbidden(&full, anchors) {
            return Ok(PrecheckReport {
                status: PrecheckStatus::BlockedByGuard,
                deduped_items: Vec::new(),
                total_requested_bytes: 0,
                recycle_bin_max_bytes: quota.max_capacity_bytes,
                recycle_bin_used_bytes: quota.used_bytes,
                available_quota_bytes: 0,
                planned_batch_bytes: 0,
                planned_batch_paths: Vec::new(),
                message: err.to_string(),
            });
        }
        raw_items.push((id, full, node.total_disk_size));
    }

    let deduped_raw = dedupe_parent_child_paths(&raw_items);
    let deduped_items: Vec<CleanCandidateItem> = deduped_raw
        .iter()
        .map(|(id, path, sz)| CleanCandidateItem {
            node_id: *id,
            display_name: store.node(*id).semantic.display_name.clone(),
            full_path: path.clone(),
            disk_size: *sz,
        })
        .collect();
    let total_requested_bytes: u64 = deduped_items.iter().map(|i| i.disk_size).sum();

    let raw_available = quota.max_capacity_bytes.saturating_sub(quota.used_bytes);
    let safe_available = ((raw_available as f64) * 0.9) as u64;

    if quota.nuke_on_delete {
        return Ok(PrecheckReport {
            status: PrecheckStatus::RecycleBinDisabled,
            deduped_items,
            total_requested_bytes,
            recycle_bin_max_bytes: quota.max_capacity_bytes,
            recycle_bin_used_bytes: quota.used_bytes,
            available_quota_bytes: 0,
            planned_batch_bytes: 0,
            planned_batch_paths: Vec::new(),
            message: "检测到当前分区已关闭系统回收站保护 (NukeOnDelete=1)，请先右键桌面回收站→属性启用保护，防止文件被直接永久删除。".to_string(),
        });
    }

    if total_requested_bytes <= safe_available {
        let planned_batch_paths = deduped_items.iter().map(|i| i.full_path.clone()).collect();
        return Ok(PrecheckReport {
            status: PrecheckStatus::Ready,
            deduped_items,
            total_requested_bytes,
            recycle_bin_max_bytes: quota.max_capacity_bytes,
            recycle_bin_used_bytes: quota.used_bytes,
            available_quota_bytes: safe_available,
            planned_batch_bytes: total_requested_bytes,
            planned_batch_paths,
            message: "五重安全核验全部通过，可安全移入系统回收站。".to_string(),
        });
    }

    if safe_available >= MIN_BATCHABLE_QUOTA_BYTES {
        let deduped_ids: Vec<NodeId> = deduped_items.iter().map(|i| i.node_id).collect();
        let (planned_batch_bytes, planned_batch_paths) =
            collect_batch_within_limit(store, &deduped_ids, safe_available, anchors);
        if planned_batch_bytes > 0 && !planned_batch_paths.is_empty() {
            return Ok(PrecheckReport {
                status: PrecheckStatus::ExceedsQuotaCanBatch,
                deduped_items,
                total_requested_bytes,
                recycle_bin_max_bytes: quota.max_capacity_bytes,
                recycle_bin_used_bytes: quota.used_bytes,
                available_quota_bytes: safe_available,
                planned_batch_bytes,
                planned_batch_paths,
                message: "本次待清理总体积超出回收站当前剩余安全配额，可先打开回收站清空旧垃圾，或按安全配额自动分批移入。".to_string(),
            });
        }
    }

    Ok(PrecheckReport {
        status: PrecheckStatus::ExceedsQuotaEmptyFirst,
        deduped_items,
        total_requested_bytes,
        recycle_bin_max_bytes: quota.max_capacity_bytes,
        recycle_bin_used_bytes: quota.used_bytes,
        available_quota_bytes: safe_available,
        planned_batch_bytes: 0,
        planned_batch_paths: Vec::new(),
        message: "系统回收站当前可用配额不足，请先点击打开系统回收站清空历史垃圾后再继续安全清理。".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::models::{
        NodeKind, PrecheckStatus, RiskLevel, SemanticInfo, SemanticSource, YellowAction,
    };
    use crate::store::TreeStore;

    fn make_sem(risk: RiskLevel) -> SemanticInfo {
        SemanticInfo {
            display_name: "test".to_string(),
            vendor: None,
            source: SemanticSource::L1Builtin,
            risk_level: risk,
            what_is_it: String::new(),
            impact_of_delete: String::new(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: None,
            ai_advice_level: None,
        }
    }

    #[test]
    fn test_precheck_dedupes_nested_green_paths_and_rejects_non_green() {
        let anchors = AnchorMap::for_test("C:");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let u = store.add_node(Some(users), "TestUser", NodeKind::Directory, 0, 10, false);
        let app = store.add_node(Some(u), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(app), "Local", NodeKind::Directory, 0, 10, false);
        let cache_a = store.add_node(Some(local), "Temp", NodeKind::Directory, 0, 10, false);
        let cache_sub = store.add_node(Some(cache_a), "sub", NodeKind::Directory, 0, 10, false);
        store.record_small_file(cache_sub, "tmp", 500, 10);
        let yellow_dir = store.add_node(Some(u), "Downloads", NodeKind::Directory, 0, 10, false);
        store.record_small_file(yellow_dir, "dat", 1000, 10);
        store.finalize_rollup(1500, true);

        store.node_mut(cache_a).semantic = make_sem(RiskLevel::Green);
        store.node_mut(cache_sub).semantic = make_sem(RiskLevel::Green);
        store.node_mut(yellow_dir).semantic = make_sem(RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        });

        let quota = RecycleQuotaInfo {
            nuke_on_delete: false,
            max_capacity_bytes: 10 * 1024 * 1024 * 1024,
            used_bytes: 0,
            drive_free_bytes: 20 * 1024 * 1024 * 1024,
        };

        assert!(
            precheck_cleanup_with_quota(&store, &[cache_a, yellow_dir], &anchors, &quota).is_err()
        );

        let rep = precheck_cleanup_with_quota(&store, &[cache_a, cache_sub], &anchors, &quota)
            .unwrap();
        assert_eq!(rep.status, PrecheckStatus::Ready);
        assert_eq!(rep.deduped_items.len(), 1);
        assert_eq!(rep.deduped_items[0].node_id, cache_a);
        assert_eq!(rep.total_requested_bytes, 500);
    }

    #[test]
    fn test_precheck_blocks_nuke_on_delete_and_plans_batch_on_over_quota() {
        let anchors = AnchorMap::for_test("C:");
        let gib = 1024 * 1024 * 1024u64;
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let u = store.add_node(Some(users), "TestUser", NodeKind::Directory, 0, 10, false);
        let app = store.add_node(Some(u), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(app), "Local", NodeKind::Directory, 0, 10, false);
        let big_cache = store.add_node(Some(local), "Temp", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(big_cache), "part1.bin", NodeKind::LargeFile, 6 * gib, 10, false);
        store.add_node(Some(big_cache), "part2.bin", NodeKind::LargeFile, 6 * gib, 10, false);
        store.add_node(Some(big_cache), "part3.bin", NodeKind::LargeFile, 6 * gib, 10, false);
        store.finalize_rollup(18 * gib, true);
        store.node_mut(big_cache).semantic = make_sem(RiskLevel::Green);

        let nuke_quota = RecycleQuotaInfo {
            nuke_on_delete: true,
            max_capacity_bytes: 15 * gib,
            used_bytes: 0,
            drive_free_bytes: 30 * gib,
        };
        let rep_nuke =
            precheck_cleanup_with_quota(&store, &[big_cache], &anchors, &nuke_quota).unwrap();
        assert_eq!(rep_nuke.status, PrecheckStatus::RecycleBinDisabled);

        let over_quota = RecycleQuotaInfo {
            nuke_on_delete: false,
            max_capacity_bytes: 15 * gib,
            used_bytes: 5 * gib,
            drive_free_bytes: 30 * gib,
        };
        let rep_batch =
            precheck_cleanup_with_quota(&store, &[big_cache], &anchors, &over_quota).unwrap();
        assert_eq!(rep_batch.status, PrecheckStatus::ExceedsQuotaCanBatch);
        assert!(rep_batch.planned_batch_bytes > 0);
        assert!(rep_batch.planned_batch_bytes <= 10 * gib);
        assert!(!rep_batch.planned_batch_paths.is_empty());
    }

    #[test]
    fn test_yellow_single_precheck_blocks_nuke_and_over_quota_and_invalid_node_id() {
        let anchors = AnchorMap::for_test("C:");
        let gib = 1024 * 1024 * 1024u64;
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let u = store.add_node(Some(users), "TestUser", NodeKind::Directory, 0, 10, false);
        let dl = store.add_node(Some(u), "Downloads", NodeKind::Directory, 0, 10, false);
        let iso = store.add_node(Some(dl), "huge.iso", NodeKind::LargeFile, 8 * gib, 10, false);
        store.finalize_rollup(8 * gib, true);
        store.node_mut(iso).semantic = make_sem(RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        });

        let nuke_quota = RecycleQuotaInfo {
            nuke_on_delete: true,
            max_capacity_bytes: 20 * gib,
            used_bytes: 0,
            drive_free_bytes: 30 * gib,
        };
        assert!(precheck_single_yellow_with_quota(&store, iso, &anchors, &nuke_quota).is_err());

        let small_quota = RecycleQuotaInfo {
            nuke_on_delete: false,
            max_capacity_bytes: 5 * gib,
            used_bytes: 0,
            drive_free_bytes: 30 * gib,
        };
        assert!(precheck_single_yellow_with_quota(&store, iso, &anchors, &small_quota).is_err());

        let ok_quota = RecycleQuotaInfo {
            nuke_on_delete: false,
            max_capacity_bytes: 20 * gib,
            used_bytes: 0,
            drive_free_bytes: 30 * gib,
        };
        assert!(precheck_single_yellow_with_quota(&store, iso, &anchors, &ok_quota).is_ok());
        assert!(precheck_single_yellow_with_quota(&store, 999_999, &anchors, &ok_quota).is_err());
    }

    #[test]
    fn test_over_quota_batching_splits_small_files_directory_on_disk() {
        let base = std::env::temp_dir().join(format!("clearmap_small_batch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        for i in 0..4 {
            std::fs::write(base.join(format!("chunk_{i}.tmp")), vec![b'S'; 300 * 1024]).unwrap();
        }

        let anchors = AnchorMap::for_test("C:");
        let mut store = TreeStore::new(&base.to_string_lossy());
        let root = store.root_id();
        let dir = store.add_node(Some(root), ".", NodeKind::Directory, 0, 10, false);
        // 模拟全是 <1MB 小文件（children 为空）但总计 1.2 MB
        store.record_small_file(dir, "tmp", 1200 * 1024, 10);
        store.finalize_rollup(1200 * 1024, true);
        store.node_mut(dir).semantic = make_sem(RiskLevel::Green);

        // 安全配额设约 720 KB，4 个 300KB 文件应能拆入 2 个文件 = 600KB
        let (planned_bytes, planned_paths) =
            collect_batch_within_limit(&store, &[dir], 720 * 1024, &anchors);
        assert!(planned_bytes > 0);
        assert!(planned_bytes <= 720 * 1024);
        assert_eq!(planned_paths.len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }
}
