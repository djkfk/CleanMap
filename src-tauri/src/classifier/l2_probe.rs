use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::core::{w, PCWSTR};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ,
};

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::cleaner::guard::assert_not_hardcoded_forbidden;
use crate::models::{
    L2BatchUpdatedItem, L2BatchUpdatedPayload, NodeKind, RiskLevel, SemanticInfo, SemanticSource,
    YellowAction,
};
use crate::privilege::to_wide_null;
use crate::store::{NodeId, TreeStore};

pub const L2_ASYNC_MIN_SIZE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeSignatureInfo {
    pub product_name: Option<String>,
    pub company_name: Option<String>,
    pub file_description: Option<String>,
}

#[derive(Clone, Debug)]
pub struct InstalledAppEntry {
    pub display_name: String,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
}

#[derive(Default, Clone, Debug)]
pub struct UninstallRegistryIndex {
    pub entries: Vec<InstalledAppEntry>,
    name_tokens: HashSet<String>,
}

impl UninstallRegistryIndex {
    pub fn is_known_installed(&self, app_or_dir_name: &str, full_path_norm: &str) -> bool {
        let low = app_or_dir_name.to_ascii_lowercase();
        if self
            .entries
            .iter()
            .any(|e| {
                e.install_location
                    .as_deref()
                    .map(|loc| !loc.is_empty() && full_path_norm.starts_with(loc))
                    .unwrap_or(false)
            })
        {
            return true;
        }
        if low.len() >= 3 && self.name_tokens.iter().any(|t| t.contains(&low) || low.contains(t)) {
            return true;
        }
        false
    }

    pub fn find_by_path(&self, full_path_norm: &str) -> Option<&InstalledAppEntry> {
        self.entries.iter().find(|e| {
            e.install_location
                .as_deref()
                .map(|loc| !loc.is_empty() && full_path_norm.starts_with(loc))
                .unwrap_or(false)
        })
    }
}

fn read_reg_sz(hkey: HKEY, name: &str) -> Option<String> {
    let name_w = to_wide_null(name);
    let mut buf = [0u16; 520];
    let mut bytes = (buf.len() * 2) as u32;
    let mut ty = 0u32;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty as *mut u32 as *mut _),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut bytes),
        )
        .is_ok()
    };
    if !ok || (ty != REG_SZ.0 && ty != REG_EXPAND_SZ.0) {
        return None;
    }
    let u16_len = (bytes as usize) / 2;
    let slice = &buf[..u16_len.min(buf.len())];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn read_uninstall_hive(root: HKEY, subkey: PCWSTR, out: &mut UninstallRegistryIndex) {
    let mut h_uninstall = HKEY::default();
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut h_uninstall) }.is_err() {
        return;
    }

    let mut idx = 0u32;
    loop {
        let mut name_buf = [0u16; 260];
        let mut name_len = name_buf.len() as u32;
        if unsafe {
            RegEnumKeyExW(
                h_uninstall,
                idx,
                windows::core::PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                windows::core::PWSTR::null(),
                None,
                None,
            )
        }
        .is_err()
        {
            break;
        }
        idx += 1;

        let mut h_app = HKEY::default();
        if unsafe {
            RegOpenKeyExW(
                h_uninstall,
                PCWSTR(name_buf.as_ptr()),
                0,
                KEY_READ,
                &mut h_app,
            )
        }
        .is_ok()
        {
            if let Some(display_name) = read_reg_sz(h_app, "DisplayName") {
                let publisher = read_reg_sz(h_app, "Publisher");
                let mut install_location = read_reg_sz(h_app, "InstallLocation")
                    .map(|p| normalize_win_path(&p));
                if install_location.is_none() {
                    if let Some(icon) = read_reg_sz(h_app, "DisplayIcon") {
                        let clean_icon = icon.split(',').next().unwrap_or("").trim_matches('"');
                        if let Some(parent) = Path::new(clean_icon).parent() {
                            let p = normalize_win_path(&parent.to_string_lossy());
                            if p.len() > 3 {
                                install_location = Some(p);
                            }
                        }
                    }
                }
                let low_name = display_name.to_ascii_lowercase();
                if low_name.len() >= 3 {
                    out.name_tokens.insert(low_name);
                }
                out.entries.push(InstalledAppEntry {
                    display_name,
                    publisher,
                    install_location,
                });
            }
            unsafe {
                let _ = RegCloseKey(h_app);
            }
        }
    }

    unsafe {
        let _ = RegCloseKey(h_uninstall);
    }
}

pub fn load_uninstall_index() -> UninstallRegistryIndex {
    let mut index = UninstallRegistryIndex::default();
    read_uninstall_hive(
        HKEY_LOCAL_MACHINE,
        w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        &mut index,
    );
    read_uninstall_hive(
        HKEY_LOCAL_MACHINE,
        w!("SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        &mut index,
    );
    read_uninstall_hive(
        HKEY_CURRENT_USER,
        w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        &mut index,
    );
    index
}

fn query_version_string(buf: &[u8], lang: u16, codepage: u16, key: &str) -> Option<String> {
    let subblock = format!(r"\StringFileInfo\{lang:04x}{codepage:04x}\{key}");
    let subblock_w = to_wide_null(&subblock);
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(subblock_w.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
    };
    if !ok || ptr.is_null() || len == 0 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let val = String::from_utf16_lossy(&slice[..end]).trim().to_string();
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

pub fn probe_pe_version_info(exe_or_dll: &Path) -> Option<PeSignatureInfo> {
    let path_w = to_wide_null(&exe_or_dll.to_string_lossy());
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(path_w.as_ptr()), Some(&mut handle)) };
    if size == 0 {
        return None;
    }

    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        GetFileVersionInfoW(
            PCWSTR(path_w.as_ptr()),
            0,
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
        .is_ok()
    };
    if !ok {
        return None;
    }

    let mut codepages: Vec<(u16, u16)> = Vec::new();
    let mut trans_ptr: *mut c_void = std::ptr::null_mut();
    let mut trans_len = 0u32;
    let has_trans = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            w!(r"\VarFileInfo\Translation"),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
    };
    if has_trans && !trans_ptr.is_null() && trans_len >= 4 {
        let count = (trans_len as usize) / 4;
        let pairs = unsafe { std::slice::from_raw_parts(trans_ptr as *const [u16; 2], count) };
        for pair in pairs {
            codepages.push((pair[0], pair[1]));
        }
    }
    for fallback in [(0x0409, 0x04B0), (0x0804, 0x04B0), (0x0409, 0x04E4), (0x0000, 0x04B0)] {
        if !codepages.contains(&fallback) {
            codepages.push(fallback);
        }
    }

    for (lang, cp) in codepages {
        let product = query_version_string(&buf, lang, cp, "ProductName");
        let company = query_version_string(&buf, lang, cp, "CompanyName");
        let desc = query_version_string(&buf, lang, cp, "FileDescription");
        if product.is_some() || company.is_some() || desc.is_some() {
            return Some(PeSignatureInfo {
                product_name: product,
                company_name: company,
                file_description: desc,
            });
        }
    }
    None
}

fn find_first_pe_within_depth(root: &Path, max_depth: usize) -> Option<PathBuf> {
    let mut queue = VecDeque::new();
    queue.push_back((root.to_path_buf(), 0usize));
    let mut dll_fallback: Option<PathBuf> = None;

    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                    if ext.eq_ignore_ascii_case("exe") {
                        return Some(p);
                    }
                    if ext.eq_ignore_ascii_case("dll") && dll_fallback.is_none() {
                        dll_fallback = Some(p);
                    }
                }
            } else if ft.is_dir() && depth < max_depth {
                queue.push_back((p, depth + 1));
            }
        }
    }
    dll_fallback
}

fn is_aggregator_container_name(store: &TreeStore, id: NodeId) -> bool {
    let node = store.node(id);
    if let Some(pid) = node.parent {
        if store.node(pid).name.eq_ignore_ascii_case("Users") {
            return true;
        }
    }
    let name = node.name.as_ref();
    name.eq_ignore_ascii_case("Users")
        || name.eq_ignore_ascii_case("AppData")
        || name.eq_ignore_ascii_case("Local")
        || name.eq_ignore_ascii_case("Roaming")
        || name.eq_ignore_ascii_case("LocalLow")
        || name.eq_ignore_ascii_case("Programs")
        || name.eq_ignore_ascii_case("Default")
        || name.eq_ignore_ascii_case("Public")
        || name.eq_ignore_ascii_case("All Users")
        || name.eq_ignore_ascii_case("Microsoft")
        || name.eq_ignore_ascii_case("Google")
        || name.eq_ignore_ascii_case("Tencent")
        || name.eq_ignore_ascii_case("Apple")
        || name.eq_ignore_ascii_case("Adobe")
        || name.eq_ignore_ascii_case("JetBrains")
        || name.eq_ignore_ascii_case("NetEase")
        || name.eq_ignore_ascii_case("Alibaba")
        || name.eq_ignore_ascii_case("ByteDance")
        || name.eq_ignore_ascii_case("Common Files")
        || name.eq_ignore_ascii_case("Packages")
        || name.eq_ignore_ascii_case("WindowsApps")
}

fn has_l1_or_protected_descendant(store: &TreeStore, id: NodeId) -> bool {
    let mut stack: Vec<NodeId> = store.node(id).children.clone();
    while let Some(cur) = stack.pop() {
        let n = store.node(cur);
        if matches!(
            n.semantic.source,
            SemanticSource::L1Builtin
                | SemanticSource::L1Fingerprint
                | SemanticSource::SystemVirtual
        ) || matches!(
            n.semantic.risk_level,
            RiskLevel::Red
                | RiskLevel::RecycleBin
                | RiskLevel::Yellow {
                    action: YellowAction::GuideOnly | YellowAction::SystemCleanTool
                }
        ) {
            return true;
        }
        for &cid in &n.children {
            stack.push(cid);
        }
    }
    false
}

pub fn is_l2_ineligible_container(store: &TreeStore, id: NodeId, anchors: &AnchorMap) -> bool {
    if id == store.root_id() || store.node(id).kind != NodeKind::Directory {
        return true;
    }
    let full_path = store.full_path(id);
    if assert_not_hardcoded_forbidden(&full_path, anchors).is_err() {
        return true;
    }
    if is_aggregator_container_name(store, id) {
        return true;
    }
    has_l1_or_protected_descendant(store, id)
}

pub fn probe_single_node_l2(
    store: &mut TreeStore,
    id: NodeId,
    reg: &UninstallRegistryIndex,
    anchors: &AnchorMap,
) -> bool {
    if store.node(id).semantic.source != SemanticSource::Unclassified
        || is_l2_ineligible_container(store, id, anchors)
    {
        return false;
    }
    let full_path = store.full_path(id);
    let pe_hint = find_first_pe_within_depth(Path::new(&full_path), 2)
        .and_then(|p| probe_pe_version_info(&p));
    probe_single_node_l2_with_pe_hint(store, id, reg, anchors, pe_hint)
}

pub fn probe_single_node_l2_with_pe_hint(
    store: &mut TreeStore,
    id: NodeId,
    reg: &UninstallRegistryIndex,
    anchors: &AnchorMap,
    pe_hint: Option<PeSignatureInfo>,
) -> bool {
    if store.node(id).semantic.source != SemanticSource::Unclassified
        || is_l2_ineligible_container(store, id, anchors)
    {
        return false;
    }
    let full_path = store.full_path(id);
    let full_norm = normalize_win_path(&full_path);
    let dir_name = store.node(id).name.to_string();

    let in_app_data_or_progdata = anchors
        .get("LOCAL_APPDATA")
        .map(|a| full_norm.starts_with(a))
        .unwrap_or(false)
        || anchors
            .get("APPDATA")
            .map(|a| full_norm.starts_with(a))
            .unwrap_or(false)
        || anchors
            .get("PROGRAM_DATA")
            .map(|a| full_norm.starts_with(a))
            .unwrap_or(false);

    if let Some(reg_entry) = reg.find_by_path(&full_norm) {
        let vendor = reg_entry.publisher.clone();
        let display_name = format!("[{}] 数据或安装目录", reg_entry.display_name);
        store.node_mut(id).semantic = SemanticInfo {
            display_name,
            vendor,
            source: SemanticSource::L2Registry,
            risk_level: RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            },
            what_is_it: format!(
                "通过本机软件安装记录识别：该目录关联已安装软件「{}」。",
                reg_entry.display_name
            ),
            impact_of_delete: "删除可能影响该软件运行或丢弃本地设置，请先打开文件夹确认再决定。".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: false,
            rule_id: None,
            ai_advice_level: None,
        };
        return true;
    }

    if let Some(pe) = pe_hint {
        let app_name = pe
            .product_name
            .clone()
            .or(pe.file_description.clone())
            .unwrap_or_else(|| dir_name.clone());
        let vendor = pe.company_name.clone();
        let installed = reg.is_known_installed(&app_name, &full_norm)
            || reg.is_known_installed(&dir_name, &full_norm);
        let suspected_residual = !installed && in_app_data_or_progdata;

        let vendor_tag = vendor.as_deref().unwrap_or(app_name.as_str());
        let display_name = if suspected_residual {
            format!("[{app_name}] 疑似已卸载软件残留")
        } else {
            format!("[{vendor_tag}] {app_name} 相关目录")
        };

        store.node_mut(id).semantic = SemanticInfo {
            display_name,
            vendor: vendor.or(Some(app_name.clone())),
            source: SemanticSource::L2PeSignature,
            risk_level: RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle,
            },
            what_is_it: if suspected_residual {
                format!("目录内检测到「{app_name}」的程序签名，但系统已安装列表未找到该软件记录，疑似卸载后的残留数据。")
            } else {
                format!("通过目录内可执行文件数字/版本签名识别，归属于「{app_name}」。")
            },
            impact_of_delete: "如您确认已卸载该软件或不再需要其本地数据，可先打开确认后通过二次确认按钮安全移入回收站。".to_string(),
            migration_guide_slug: None,
            is_suspected_residual: suspected_residual,
            rule_id: None,
            ai_advice_level: None,
        };
        return true;
    }

    if in_app_data_or_progdata && !reg.is_known_installed(&dir_name, &full_norm) {
        // 仅在 AppData/ProgramData 的直接一级/二级软件目录且确实无安装记录时标注疑似残留，避免对个人文件夹误报
        let parent_norm = store
            .node(id)
            .parent
            .map(|pid| normalize_win_path(&store.full_path(pid)))
            .unwrap_or_default();
        let is_direct_app_bucket = ["LOCAL_APPDATA", "APPDATA", "PROGRAM_DATA"]
            .iter()
            .filter_map(|k| anchors.get(k))
            .any(|a| a == parent_norm);
        if is_direct_app_bucket {
            store.node_mut(id).semantic = SemanticInfo {
                display_name: format!("[{dir_name}] 疑似已卸载软件残留"),
                vendor: Some(dir_name.clone()),
                source: SemanticSource::L2Registry,
                risk_level: RiskLevel::Yellow {
                    action: YellowAction::ConfirmRecycle,
                },
                what_is_it: format!("位于应用数据区的「{dir_name}」目录，但在本机已安装软件清单中未查到对应安装记录。"),
                impact_of_delete: "若您之前已卸载该软件，此处多为残留缓存或旧配置，建议打开确认后清理。".to_string(),
                migration_guide_slug: None,
                is_suspected_residual: true,
                rule_id: None,
                ai_advice_level: None,
            };
            return true;
        }
    }

    false
}

pub fn collect_l2_background_candidates(store: &TreeStore, anchors: &AnchorMap) -> Vec<NodeId> {
    let mut list: Vec<(NodeId, u64)> = store
        .nodes()
        .iter()
        .filter(|n| {
            n.id != store.root_id()
                && n.kind == NodeKind::Directory
                && n.semantic.source == SemanticSource::Unclassified
                && n.total_disk_size >= L2_ASYNC_MIN_SIZE_BYTES
                && !is_l2_ineligible_container(store, n.id, anchors)
        })
        .map(|n| (n.id, n.total_disk_size))
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1));
    list.into_iter().take(200).map(|(id, _)| id).collect()
}

pub fn spawn_l2_background_enrichment<F>(
    tree_lock: Arc<parking_lot::RwLock<Option<TreeStore>>>,
    scan_id: u64,
    active_scan_id: Arc<std::sync::atomic::AtomicU64>,
    reg: Arc<UninstallRegistryIndex>,
    anchors: AnchorMap,
    on_batch: F,
) where
    F: Fn(L2BatchUpdatedPayload) + Send + 'static,
{
    std::thread::spawn(move || {
        let candidates = {
            let guard = tree_lock.read();
            let Some(store) = guard.as_ref() else {
                return;
            };
            collect_l2_background_candidates(store, &anchors)
        };
        if candidates.is_empty() {
            return;
        }

        let mut updated_nodes = Vec::new();
        for node_id in candidates {
            // 若期间开启了新一轮扫描，自动中止旧探测
            if active_scan_id.load(std::sync::atomic::Ordering::Relaxed) != scan_id + 1
                && active_scan_id.load(std::sync::atomic::Ordering::Relaxed) != scan_id
            {
                break;
            }
            let path_opt = {
                let guard = tree_lock.read();
                guard.as_ref().map(|s| s.full_path(node_id))
            };
            let Some(full_path) = path_opt else { break };
            let pe_hint = find_first_pe_within_depth(Path::new(&full_path), 2)
                .and_then(|p| probe_pe_version_info(&p));

            let mut guard = tree_lock.write();
            let Some(store) = guard.as_mut() else {
                break;
            };
            if probe_single_node_l2_with_pe_hint(store, node_id, &reg, &anchors, pe_hint) {
                let n = store.node(node_id);
                updated_nodes.push(L2BatchUpdatedItem {
                    node_id,
                    display_name: n.semantic.display_name.clone(),
                    vendor: n.semantic.vendor.clone(),
                    risk_level: n.semantic.risk_level,
                });
                if updated_nodes.len() >= 10 {
                    let batch = std::mem::take(&mut updated_nodes);
                    drop(guard);
                    on_batch(L2BatchUpdatedPayload {
                        updated_nodes: batch,
                    });
                }
            }
        }
        if !updated_nodes.is_empty() {
            on_batch(L2BatchUpdatedPayload { updated_nodes });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::models::{NodeKind, RiskLevel, YellowAction};
    use crate::store::TreeStore;

    #[test]
    fn test_probe_pe_version_info_reads_notepad_exe() {
        let info = probe_pe_version_info(Path::new(r"C:\Windows\System32\notepad.exe"))
            .expect("notepad.exe should have PE version info");
        assert!(info
            .company_name
            .as_deref()
            .unwrap_or("")
            .contains("Microsoft"));
        assert!(!info.product_name.as_deref().unwrap_or("").is_empty());
    }

    #[test]
    fn test_l2_marks_suspected_residual_when_absent_from_uninstall() {
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let user = store.add_node(Some(users), "TestUser", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(user), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let old_app = store.add_node(
            Some(local),
            "OldRemovedApp",
            NodeKind::Directory,
            50_000_000,
            10,
            false,
        );
        store.finalize_rollup(50_000_000, true);

        let anchors = AnchorMap::for_test("C:");
        let empty_reg = UninstallRegistryIndex::default();
        let updated = probe_single_node_l2_with_pe_hint(
            &mut store,
            old_app,
            &empty_reg,
            &anchors,
            Some(PeSignatureInfo {
                product_name: Some("OldRemovedApp".to_string()),
                company_name: Some("LegacySoft".to_string()),
                file_description: None,
            }),
        );
        assert!(updated);
        assert!(store.node(old_app).semantic.is_suspected_residual);
        assert_eq!(
            store.node(old_app).semantic.risk_level,
            RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle
            }
        );
    }

    #[test]
    fn test_l2_never_labels_system_roots_or_vendor_aggregator_containers() {
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\an");
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let user = store.add_node(Some(users), "an", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(user), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let workbuddy = store.add_node(Some(local), "WorkBuddy", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(workbuddy), "WorkBuddy.exe", NodeKind::LargeFile, 50_000_000, 10, false);

        let roaming = store.add_node(Some(appdata), "Roaming", NodeKind::Directory, 0, 10, false);
        let tencent = store.add_node(Some(roaming), "Tencent", NodeKind::Directory, 0, 10, false);
        let teniodl = store.add_node(Some(tencent), "TenioDL", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(teniodl), "TenioDL.dll", NodeKind::LargeFile, 80_000_000, 10, false);
        store.finalize_rollup(130_000_000, true);

        let empty_reg = UninstallRegistryIndex::default();
        let workbuddy_pe = Some(PeSignatureInfo {
            product_name: Some("WorkBuddy".to_string()),
            company_name: Some("Tencent Technology (Shenzhen) Company Limited".to_string()),
            file_description: None,
        });
        let teniodl_pe = Some(PeSignatureInfo {
            product_name: Some("Tencent TenioDL".to_string()),
            company_name: Some("Tencent".to_string()),
            file_description: None,
        });

        // 系统/用户根容器与多软件厂商聚合容器绝不能被 L2 误标
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, users, &empty_reg, &anchors, workbuddy_pe.clone()));
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, user, &empty_reg, &anchors, workbuddy_pe.clone()));
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, appdata, &empty_reg, &anchors, workbuddy_pe.clone()));
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, local, &empty_reg, &anchors, workbuddy_pe.clone()));
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, roaming, &empty_reg, &anchors, teniodl_pe.clone()));
        assert!(!probe_single_node_l2_with_pe_hint(&mut store, tencent, &empty_reg, &anchors, teniodl_pe.clone()));

        // 独立软件目录 WorkBuddy / TenioDL 仍可正常由 L2 识别
        assert!(probe_single_node_l2_with_pe_hint(&mut store, workbuddy, &empty_reg, &anchors, workbuddy_pe));
        assert!(probe_single_node_l2_with_pe_hint(&mut store, teniodl, &empty_reg, &anchors, teniodl_pe));
    }
}
