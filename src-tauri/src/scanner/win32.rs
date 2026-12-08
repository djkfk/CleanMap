use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_deque::{Injector, Steal, Worker};
use parking_lot::Mutex;
use windows::core::PCWSTR;
use windows::Wdk::Storage::FileSystem::{
    FileIdBothDirectoryInformation, NtQueryDirectoryFile, FILE_ID_BOTH_DIR_INFORMATION,
};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, NTSTATUS, STATUS_NO_MORE_FILES, STATUS_SUCCESS,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetDiskFreeSpaceExW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FIND_FIRST_EX_LARGE_FETCH, OPEN_EXISTING, WIN32_FIND_DATAW,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

use crate::models::{NodeKind, ScanProgressPayload};
use crate::privilege::{enable_backup_privilege, is_process_elevated, to_wide_null};
use crate::scanner::{DiskScanner, ScanError};
use crate::store::{NodeId, TreeStore, LARGE_FILE_THRESHOLD_BYTES};

const IO_REPARSE_TAG_CLOUD_MASK: u32 = 0xFFFF_0000;
const IO_REPARSE_TAG_CLOUD_PREFIX: u32 = 0x9000_0000;
const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
const IO_REPARSE_TAG_CLOUD_ALT: u32 = 0x8000_001A;
const FILETIME_UNIX_EPOCH_DIFF_SECS: i64 = 11_644_473_600;
const PROGRESS_THROTTLE_MS: u64 = 150;
const NT_QUERY_BUF_U64_LEN: usize = 8192; // 64 KB aligned

pub fn is_cloud_only_placeholder(attrs: u32, reparse_tag: u32) -> bool {
    if (attrs & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0)) != 0 {
        return true;
    }
    if reparse_tag != 0
        && reparse_tag != IO_REPARSE_TAG_WOF
        && ((reparse_tag & IO_REPARSE_TAG_CLOUD_MASK) == IO_REPARSE_TAG_CLOUD_PREFIX
            || reparse_tag == IO_REPARSE_TAG_CLOUD_ALT)
    {
        return true;
    }
    false
}

/// 纯函数：针对相同非零 FileIndex 的硬链接集合，仅完整路径字典序最小者保留物理体积，其余归零。
pub fn deduplicate_hardlink_winner(paths_with_file_id: &[(u64, String, u64)]) -> HashMap<String, u64> {
    let mut best_by_id: HashMap<u64, (&str, u64)> = HashMap::new();
    let mut result = HashMap::with_capacity(paths_with_file_id.len());

    for (file_id, path, size) in paths_with_file_id {
        if *file_id == 0 {
            result.insert(path.clone(), *size);
            continue;
        }
        result.insert(path.clone(), 0);
        best_by_id
            .entry(*file_id)
            .and_modify(|(winner_path, winner_size)| {
                if path.as_str() < *winner_path {
                    *winner_path = path.as_str();
                    *winner_size = *size;
                }
            })
            .or_insert((path.as_str(), *size));
    }

    for (_, (winner_path, winner_size)) in best_by_id {
        result.insert(winner_path.to_string(), winner_size);
    }
    result
}

pub fn to_extended_path(path: &str) -> String {
    if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
        return path.to_string();
    }
    let trimmed = if path.len() > 3 {
        path.trim_end_matches(['\\', '/'])
    } else {
        path
    };
    if let Some(rest) = trimmed.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{rest}")
    } else {
        format!(r"\\?\{trimmed}")
    }
}

fn filetime_to_unix_secs(ft_100ns: i64) -> i64 {
    if ft_100ns <= 0 {
        return 0;
    }
    ((ft_100ns / 10_000_000) - FILETIME_UNIX_EPOCH_DIFF_SECS).max(0)
}

#[derive(Clone, Debug)]
struct ScannedEntry {
    name: String,
    is_dir: bool,
    is_reparse: bool,
    disk_size: u64,
    file_id: u64,
    mtime: i64,
}

#[derive(Clone, Debug)]
struct HardlinkSite {
    dir_id: NodeId,
    name: Box<str>,
    large_node_id: Option<NodeId>,
    size: u64,
}

#[derive(Default)]
struct HardlinkTracker {
    shards: Vec<Mutex<HashMap<u64, HardlinkSite>>>,
    conflicts: Mutex<HashMap<u64, Vec<HardlinkSite>>>,
}

impl HardlinkTracker {
    fn new() -> Self {
        let mut shards = Vec::with_capacity(64);
        for _ in 0..64 {
            shards.push(Mutex::new(HashMap::new()));
        }
        Self {
            shards,
            conflicts: Mutex::new(HashMap::new()),
        }
    }

    fn record_batch(&self, items: Vec<(u64, HardlinkSite)>) {
        if items.is_empty() {
            return;
        }
        let mut by_shard: [Vec<(u64, HardlinkSite)>; 64] = std::array::from_fn(|_| Vec::new());
        for (fid, site) in items {
            if fid != 0 && site.size > 0 {
                by_shard[(fid as usize) & 63].push((fid, site));
            }
        }
        let mut new_conflicts = Vec::new();
        for (idx, bucket) in by_shard.into_iter().enumerate() {
            if bucket.is_empty() {
                continue;
            }
            let mut shard = self.shards[idx].lock();
            for (fid, site) in bucket {
                if let Some(first) = shard.get(&fid) {
                    new_conflicts.push((fid, first.clone(), site));
                } else {
                    shard.insert(fid, site);
                }
            }
        }
        if !new_conflicts.is_empty() {
            let mut conflicts = self.conflicts.lock();
            for (fid, first, site) in new_conflicts {
                let list = conflicts.entry(fid).or_insert_with(|| vec![first]);
                list.push(site);
            }
        }
    }

    fn apply_dedup(self, store: &mut TreeStore) {
        let conflicts = self.conflicts.into_inner();
        if conflicts.is_empty() {
            return;
        }

        // 将所有发生硬链接重复的组，按完整路径字典序最小者唯一保留，其余副本从所属目录/节点扣减体积
        let mut dir_small_deducts: HashMap<NodeId, u64> = HashMap::new();
        for (_file_id, sites) in conflicts {
            let mut keyed: Vec<(String, HardlinkSite)> = sites
                .into_iter()
                .map(|s| {
                    let dir_path = store.full_path(s.dir_id);
                    let sep = if dir_path.ends_with('\\') { "" } else { "\\" };
                    let full = format!("{dir_path}{sep}{}", s.name);
                    (full, s)
                })
                .collect();

            keyed.sort_by(|a, b| a.0.cmp(&b.0));

            // index 0 为字典序最小赢家，保留；其余全部扣减其重复计费
            for (_, loser) in keyed.into_iter().skip(1) {
                if let Some(large_id) = loser.large_node_id {
                    store.node_mut(large_id).total_disk_size = 0;
                } else {
                    *dir_small_deducts.entry(loser.dir_id).or_insert(0) += loser.size;
                }
            }
        }

        for (dir_id, deduct) in dir_small_deducts {
            // 直接扣减目录在 finalize_rollup 前未聚合完的小文件扣减额（通过负向修正节点基础大小? 不，直接在目录上扣减 small_files 需暴露方法或先记账！）
            // 方案：在 TreeStore 上加一个 adjust_small_file_deduction 或在 add_small_deduction，这里先直接调用 store 方法。
            store.deduct_small_files_size(dir_id, deduct);
        }
    }
}

fn read_directory_nt_or_fallback(dir_path: &str) -> Vec<ScannedEntry> {
    let ext_path = to_extended_path(dir_path);
    let path_w = to_wide_null(&ext_path);

    let handle = unsafe {
        CreateFileW(
            PCWSTR(path_w.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    };

    let Ok(handle) = handle else {
        return Vec::new();
    };
    if handle.is_invalid() {
        return Vec::new();
    }

    let mut entries = Vec::new();
    let mut buf = vec![0u64; NT_QUERY_BUF_U64_LEN];
    let mut restart_scan = true;
    let mut need_fallback = false;

    loop {
        let mut io_status = IO_STATUS_BLOCK::default();
        let status: NTSTATUS = unsafe {
            NtQueryDirectoryFile(
                handle,
                None,
                None,
                None,
                &mut io_status,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * size_of::<u64>()) as u32,
                FileIdBothDirectoryInformation,
                false,
                None,
                restart_scan,
            )
        };
        restart_scan = false;

        if status == STATUS_NO_MORE_FILES {
            break;
        }
        if status != STATUS_SUCCESS {
            if entries.is_empty() {
                need_fallback = true;
            }
            break;
        }

        let base_ptr = buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            let info = unsafe { &*(base_ptr.add(offset) as *const FILE_ID_BOTH_DIR_INFORMATION) };
            let name_len = (info.FileNameLength as usize) / 2;
            let name_slice = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), name_len) };
            let name = String::from_utf16_lossy(name_slice);

            if name != "." && name != ".." {
                let attrs = info.FileAttributes;
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
                let reparse_tag = if is_reparse { info.EaSize } else { 0 };
                let is_cloud = is_cloud_only_placeholder(attrs, reparse_tag);

                let disk_size = if is_dir || is_cloud {
                    0
                } else {
                    info.AllocationSize.max(0) as u64
                };
                let file_id = if is_dir || is_cloud {
                    0
                } else {
                    info.FileId as u64
                };
                let mtime = filetime_to_unix_secs(info.LastWriteTime);

                entries.push(ScannedEntry {
                    name,
                    is_dir,
                    is_reparse,
                    disk_size,
                    file_id,
                    mtime,
                });
            }

            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
    }

    unsafe {
        let _ = CloseHandle(handle);
    }

    if need_fallback {
        return read_directory_find_first(dir_path);
    }
    entries
}

fn read_directory_find_first(dir_path: &str) -> Vec<ScannedEntry> {
    let mut pattern = to_extended_path(dir_path);
    if !pattern.ends_with('\\') {
        pattern.push('\\');
    }
    pattern.push('*');
    let pattern_w = to_wide_null(&pattern);

    let mut find_data = WIN32_FIND_DATAW::default();
    let handle: Result<HANDLE, _> = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern_w.as_ptr()),
            FindExInfoBasic,
            &mut find_data as *mut _ as *mut c_void,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    let Ok(handle) = handle else {
        return Vec::new();
    };
    if handle.is_invalid() {
        return Vec::new();
    }

    let mut entries = Vec::new();
    loop {
        let name_len = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name = String::from_utf16_lossy(&find_data.cFileName[..name_len]);
        if name != "." && name != ".." {
            let attrs = find_data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
            let reparse_tag = if is_reparse { find_data.dwReserved0 } else { 0 };
            let is_cloud = is_cloud_only_placeholder(attrs, reparse_tag);
            let logical =
                ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64);
            let disk_size = if is_dir || is_cloud { 0 } else { logical };
            let ft = ((find_data.ftLastWriteTime.dwHighDateTime as i64) << 32)
                | (find_data.ftLastWriteTime.dwLowDateTime as i64);

            entries.push(ScannedEntry {
                name,
                is_dir,
                is_reparse,
                disk_size,
                file_id: 0,
                mtime: filetime_to_unix_secs(ft),
            });
        }

        if unsafe { FindNextFileW(handle, &mut find_data) }.is_err() {
            break;
        }
    }
    unsafe {
        let _ = FindClose(handle);
    }
    entries
}

fn query_drive_used_bytes_for_path(root_path: &str) -> u64 {
    let trimmed = root_path.trim();
    if trimmed.len() <= 3 && trimmed.contains(':') {
        let root_w = to_wide_null(if trimmed.ends_with('\\') {
            trimmed.to_string()
        } else {
            format!("{trimmed}\\")
        }
        .as_str());
        let mut total = 0u64;
        let mut free = 0u64;
        if unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root_w.as_ptr()),
                None,
                Some(&mut total),
                Some(&mut free),
            )
            .is_ok()
        } {
            return total.saturating_sub(free);
        }
    }
    0
}

pub struct Win32ParallelScanner {
    pub num_threads: usize,
    pub scan_id: u64,
}

impl Default for Win32ParallelScanner {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        Self {
            num_threads: (cpus * 2).min(16).max(2),
            scan_id: 1,
        }
    }
}

impl DiskScanner for Win32ParallelScanner {
    fn scan(
        &self,
        root_path: &str,
        cancel: Arc<AtomicBool>,
        on_progress: Box<dyn Fn(ScanProgressPayload) + Send + Sync>,
    ) -> Result<TreeStore, ScanError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }
        if !Path::new(root_path).exists() {
            return Err(ScanError::InvalidPath(root_path.to_string()));
        }

        let elevated = is_process_elevated();
        if elevated {
            let _ = enable_backup_privilege();
        }

        let start = Instant::now();
        let total_used_bytes = query_drive_used_bytes_for_path(root_path);

        let store = Arc::new(Mutex::new(TreeStore::new(root_path)));
        let root_id = store.lock().root_id();

        let injector = Arc::new(Injector::<(NodeId, String)>::new());
        let active_tasks = Arc::new(AtomicUsize::new(1));
        injector.push((root_id, root_path.to_string()));

        let scanned_files = Arc::new(AtomicU64::new(0));
        let scanned_bytes = Arc::new(AtomicU64::new(0));
        let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_millis(PROGRESS_THROTTLE_MS)));
        let hardlinks = Arc::new(HardlinkTracker::new());
        let on_progress = Arc::new(on_progress);

        let mut workers = Vec::with_capacity(self.num_threads);
        let mut stealers = Vec::with_capacity(self.num_threads);
        for _ in 0..self.num_threads {
            let w = Worker::new_fifo();
            stealers.push(w.stealer());
            workers.push(w);
        }
        let stealers = Arc::new(stealers);

        std::thread::scope(|scope| {
            for worker in workers {
                let injector = Arc::clone(&injector);
                let stealers = Arc::clone(&stealers);
                let active_tasks = Arc::clone(&active_tasks);
                let cancel = Arc::clone(&cancel);
                let store = Arc::clone(&store);
                let scanned_files = Arc::clone(&scanned_files);
                let scanned_bytes = Arc::clone(&scanned_bytes);
                let last_emit = Arc::clone(&last_emit);
                let hardlinks = Arc::clone(&hardlinks);
                let on_progress = Arc::clone(&on_progress);
                let scan_id = self.scan_id;

                scope.spawn(move || loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }

                    let task = worker.pop().or_else(|| {
                        std::iter::repeat_with(|| {
                            injector.steal_batch_and_pop(&worker).or_else(|| {
                                stealers
                                    .iter()
                                    .map(|s| s.steal())
                                    .find(|s| !s.is_retry())
                                    .unwrap_or(Steal::Empty)
                            })
                        })
                        .find(|s| !s.is_retry())
                        .and_then(|s| s.success())
                    });

                    let Some((dir_id, dir_path)) = task else {
                        if active_tasks.load(Ordering::Acquire) == 0 {
                            break;
                        }
                        std::thread::sleep(Duration::from_micros(200));
                        continue;
                    };

                    let entries = read_directory_nt_or_fallback(&dir_path);
                    let mut child_dirs: Vec<(String, bool, i64)> = Vec::new();
                    let mut large_files: Vec<(String, u64, u64, i64)> = Vec::new();
                    let mut small_files: Vec<(String, u64, u64, i64)> = Vec::new();
                    let mut local_files = 0u64;
                    let mut local_bytes = 0u64;

                    for entry in entries {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if entry.is_dir {
                            child_dirs.push((entry.name, entry.is_reparse, entry.mtime));
                        } else {
                            local_files += 1;
                            local_bytes = local_bytes.saturating_add(entry.disk_size);
                            if entry.disk_size >= LARGE_FILE_THRESHOLD_BYTES {
                                large_files.push((
                                    entry.name,
                                    entry.disk_size,
                                    entry.file_id,
                                    entry.mtime,
                                ));
                            } else {
                                small_files.push((
                                    entry.name,
                                    entry.disk_size,
                                    entry.file_id,
                                    entry.mtime,
                                ));
                            }
                        }
                    }

                    let mut next_queue: Vec<(NodeId, String)> = Vec::new();
                    let mut hl_records: Vec<(u64, HardlinkSite)> = Vec::new();

                    {
                        let mut guard = store.lock();
                        for (name, is_reparse, mtime) in child_dirs {
                            let child_id = guard.add_node(
                                Some(dir_id),
                                &name,
                                NodeKind::Directory,
                                0,
                                mtime,
                                is_reparse,
                            );
                            // 绝不递归穿透任何 NTFS 重解析点目录（Symlink/Junction）
                            if !is_reparse {
                                let sep = if dir_path.ends_with('\\') { "" } else { "\\" };
                                next_queue.push((child_id, format!("{dir_path}{sep}{name}")));
                            }
                        }
                        for (name, size, file_id, mtime) in large_files {
                            let large_id = guard.add_node(
                                Some(dir_id),
                                &name,
                                NodeKind::LargeFile,
                                size,
                                mtime,
                                false,
                            );
                            if file_id != 0 && size > 0 {
                                hl_records.push((
                                    file_id,
                                    HardlinkSite {
                                        dir_id,
                                        name: name.into_boxed_str(),
                                        large_node_id: Some(large_id),
                                        size,
                                    },
                                ));
                            }
                        }
                        for (name, size, file_id, mtime) in small_files {
                            let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
                            guard.record_small_file(dir_id, ext, size, mtime);
                            if file_id != 0 && size > 0 {
                                hl_records.push((
                                    file_id,
                                    HardlinkSite {
                                        dir_id,
                                        name: name.into_boxed_str(),
                                        large_node_id: None,
                                        size,
                                    },
                                ));
                            }
                        }
                    }

                    hardlinks.record_batch(hl_records);

                    if !next_queue.is_empty() {
                        active_tasks.fetch_add(next_queue.len(), Ordering::Release);
                        for item in next_queue {
                            worker.push(item);
                        }
                    }
                    active_tasks.fetch_sub(1, Ordering::Release);

                    let total_f = scanned_files.fetch_add(local_files, Ordering::Relaxed) + local_files;
                    let total_b = scanned_bytes.fetch_add(local_bytes, Ordering::Relaxed) + local_bytes;

                    if let Some(mut ts) = last_emit.try_lock() {
                        if ts.elapsed() >= Duration::from_millis(PROGRESS_THROTTLE_MS) {
                            *ts = Instant::now();
                            let pct = if total_used_bytes > 0 {
                                ((total_b as f64 / total_used_bytes as f64) * 100.0).min(99.0)
                            } else {
                                50.0
                            };
                            on_progress(ScanProgressPayload {
                                scan_id,
                                scanned_files: total_f,
                                scanned_bytes: total_b,
                                total_used_bytes,
                                percent: pct,
                                elapsed_ms: start.elapsed().as_millis() as u64,
                                current_hint_path: dir_path,
                            });
                        }
                    }
                });
            }
        });

        if cancel.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }

        let mut tree = Arc::try_unwrap(store)
            .expect("all worker threads exited")
            .into_inner();
        let tracker = Arc::try_unwrap(hardlinks).unwrap_or_else(|_| HardlinkTracker::new());
        tracker.apply_dedup(&mut tree);
        tree.finalize_rollup(total_used_bytes, elevated);

        Ok(tree)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::Instant;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };

    #[test]
    fn test_hardlink_dedup_is_deterministic_regardless_of_thread_order() {
        let base = std::env::temp_dir().join(format!("clearmap_hl_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("b_dir")).unwrap();
        std::fs::create_dir_all(base.join("a_dir")).unwrap();
        std::fs::create_dir_all(base.join("c_dir")).unwrap();

        let payload = vec![b'X'; 1500 * 1024]; // 1.5 MB (>1MB LargeFile)
        let f1 = base.join("b_dir").join("target.bin");
        let f2 = base.join("a_dir").join("target.bin"); // 字典序最小
        let f3 = base.join("c_dir").join("target.bin");
        std::fs::write(&f1, &payload).unwrap();
        std::fs::hard_link(&f1, &f2).unwrap();
        std::fs::hard_link(&f1, &f3).unwrap();

        let scanner = Win32ParallelScanner::default();
        for _ in 0..5 {
            let store = scanner
                .scan(
                    &base.to_string_lossy(),
                    Arc::new(AtomicBool::new(false)),
                    Box::new(|_| {}),
                )
                .expect("scan must succeed");

            let a_id = store.find_child_ci(store.root_id(), "a_dir").unwrap();
            let b_id = store.find_child_ci(store.root_id(), "b_dir").unwrap();
            let c_id = store.find_child_ci(store.root_id(), "c_dir").unwrap();

            assert!(store.node(a_id).total_disk_size >= payload.len() as u64);
            assert_eq!(store.node(b_id).total_disk_size, 0);
            assert_eq!(store.node(c_id).total_disk_size, 0);
            assert_eq!(
                store.node(store.root_id()).total_disk_size,
                store.node(a_id).total_disk_size
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_reparse_point_junction_is_not_traversed_and_avoids_cycle() {
        let base = std::env::temp_dir().join(format!("clearmap_junc_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(base.join("sample.dat"), vec![b'A'; 1200 * 1024]).unwrap();

        let junc = sub.join("loop_back");
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junc.to_string_lossy(),
                &base.to_string_lossy(),
            ])
            .status()
            .expect("invoke mklink");
        assert!(status.success());

        let start = Instant::now();
        let scanner = Win32ParallelScanner::default();
        let store = scanner
            .scan(
                &base.to_string_lossy(),
                Arc::new(AtomicBool::new(false)),
                Box::new(|_| {}),
            )
            .expect("scan with cycle junction must finish");
        assert!(start.elapsed().as_secs_f64() < 1.0);

        let sub_id = store.find_child_ci(store.root_id(), "sub").unwrap();
        let junc_id = store.find_child_ci(sub_id, "loop_back").unwrap();
        assert!(store.node(junc_id).is_reparse_point);
        assert_eq!(store.node(junc_id).total_disk_size, 0);

        let _ = Command::new("cmd")
            .args(["/C", "rmdir", &junc.to_string_lossy()])
            .status();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_cloud_placeholder_attributes_filtered_to_zero() {
        assert!(is_cloud_only_placeholder(
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0,
            0
        ));
        assert!(is_cloud_only_placeholder(
            FILE_ATTRIBUTE_RECALL_ON_OPEN.0,
            0
        ));
        assert!(is_cloud_only_placeholder(0, 0x9000_001A));
        assert!(!is_cloud_only_placeholder(0x20, 0));
    }

    #[test]
    fn test_cancel_token_stops_scan_within_budget() {
        let scanner = Win32ParallelScanner::default();
        let cancel = Arc::new(AtomicBool::new(true));
        let res = scanner.scan("C:\\Windows", cancel, Box::new(|_| {}));
        assert!(matches!(res, Err(ScanError::Cancelled)));
    }
}
