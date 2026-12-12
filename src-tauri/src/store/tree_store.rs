use std::collections::HashMap;

use crate::models::{NodeKind, RiskLevel, SemanticInfo, SemanticSource};

pub type NodeId = u32;
pub const LARGE_FILE_THRESHOLD_BYTES: u64 = 1024 * 1024;
const VIRTUAL_UNACCOUNTED_MIN_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct FileNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub name: Box<str>,
    pub kind: NodeKind,
    pub is_reparse_point: bool,
    pub total_disk_size: u64,
    pub file_count: u64,
    pub latest_mtime: i64,
    pub children: Vec<NodeId>,
    pub top_exts: [(u16, u32); 3],
    pub semantic: SemanticInfo,
}

#[derive(Default, Clone, Debug)]
struct DirAgg {
    small_files_size: u64,
    small_files_count: u64,
    ext_bytes: Vec<(u16, u64)>,
}

#[derive(Debug)]
struct ExtInterner {
    exts: Vec<String>,
    map: HashMap<String, u16>,
}

impl Default for ExtInterner {
    fn default() -> Self {
        let mut map = HashMap::new();
        map.insert(String::new(), 0);
        Self {
            exts: vec![String::new()],
            map,
        }
    }
}

impl ExtInterner {
    fn intern(&mut self, ext: &str) -> u16 {
        let normalized = ext.trim_start_matches('.').to_ascii_lowercase();
        if let Some(&id) = self.map.get(&normalized) {
            return id;
        }
        if self.exts.len() >= u16::MAX as usize {
            return 0;
        }
        let id = self.exts.len() as u16;
        self.exts.push(normalized.clone());
        self.map.insert(normalized, id);
        id
    }

    fn get(&self, id: u16) -> &str {
        self.exts.get(id as usize).map(String::as_str).unwrap_or("")
    }
}

#[derive(Debug)]
pub struct TreeStore {
    nodes: Vec<FileNode>,
    aggs: Vec<DirAgg>,
    ext_interner: ExtInterner,
    root_id: NodeId,
}

impl TreeStore {
    pub fn new(root_path: &str) -> Self {
        let normalized_root = if root_path.len() == 2 && root_path.ends_with(':') {
            format!("{root_path}\\")
        } else {
            root_path.to_string()
        };
        let mut store = Self {
            nodes: Vec::with_capacity(1024),
            aggs: Vec::with_capacity(1024),
            ext_interner: ExtInterner::default(),
            root_id: 0,
        };
        store.root_id = store.add_node(None, &normalized_root, NodeKind::Directory, 0, 0, false);
        store
    }

    pub fn root_id(&self) -> NodeId {
        self.root_id
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn node(&self, id: NodeId) -> &FileNode {
        &self.nodes[id as usize]
    }

    pub fn get(&self, id: NodeId) -> Option<&FileNode> {
        self.nodes.get(id as usize)
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut FileNode {
        &mut self.nodes[id as usize]
    }

    pub fn nodes(&self) -> &[FileNode] {
        &self.nodes
    }

    pub fn ext_name(&self, ext_id: u16) -> &str {
        self.ext_interner.get(ext_id)
    }

    pub fn add_node(
        &mut self,
        parent: Option<NodeId>,
        name: &str,
        kind: NodeKind,
        size: u64,
        mtime: i64,
        is_reparse: bool,
    ) -> NodeId {
        let id = self.nodes.len() as NodeId;
        let file_count = if kind == NodeKind::LargeFile { 1 } else { 0 };
        let node = FileNode {
            id,
            parent,
            name: name.into(),
            kind,
            is_reparse_point: is_reparse,
            total_disk_size: size,
            file_count,
            latest_mtime: mtime,
            children: Vec::new(),
            top_exts: [(0, 0); 3],
            semantic: SemanticInfo::default(),
        };
        self.nodes.push(node);
        if !self.aggs.is_empty() || id == 0 {
            self.aggs.push(DirAgg::default());
        }
        if let Some(pid) = parent {
            self.nodes[pid as usize].children.push(id);
        }
        id
    }

    pub fn record_small_file(&mut self, dir_id: NodeId, ext: &str, disk_size: u64, mtime: i64) {
        let idx = dir_id as usize;
        if idx >= self.nodes.len() {
            return;
        }
        if self.aggs.len() <= idx {
            self.aggs.resize_with(self.nodes.len(), DirAgg::default);
        }
        let ext_id = self.ext_interner.intern(ext);
        let agg = &mut self.aggs[idx];
        agg.small_files_size = agg.small_files_size.saturating_add(disk_size);
        agg.small_files_count = agg.small_files_count.saturating_add(1);
        if let Some(entry) = agg.ext_bytes.iter_mut().find(|(id, _)| *id == ext_id) {
            entry.1 = entry.1.saturating_add(disk_size);
        } else {
            agg.ext_bytes.push((ext_id, disk_size));
        }
        let node = &mut self.nodes[idx];
        if mtime > node.latest_mtime {
            node.latest_mtime = mtime;
        }
    }

    pub fn deduct_small_files_size(&mut self, dir_id: NodeId, deduct_bytes: u64) {
        let idx = dir_id as usize;
        if let Some(agg) = self.aggs.get_mut(idx) {
            agg.small_files_size = agg.small_files_size.saturating_sub(deduct_bytes);
        }
    }

    pub fn finalize_rollup(&mut self, disk_used_bytes: u64, is_elevated: bool) {
        // 使用显式栈进行后序遍历汇总，避免深目录栈溢出
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack = vec![(self.root_id, false)];
        while let Some((id, visited)) = stack.pop() {
            if visited {
                order.push(id);
            } else {
                stack.push((id, true));
                for &cid in &self.nodes[id as usize].children {
                    stack.push((cid, false));
                }
            }
        }

        for id in order {
            let idx = id as usize;
            let kind = self.nodes[idx].kind;
            if kind != NodeKind::Directory {
                continue;
            }

            let mut total_size = self.aggs.get(idx).map(|a| a.small_files_size).unwrap_or(0);
            let mut total_count = self.aggs.get(idx).map(|a| a.small_files_count).unwrap_or(0);
            let mut latest_mtime = self.nodes[idx].latest_mtime;

            let children = self.nodes[idx].children.clone();
            for &cid in &children {
                let child = &self.nodes[cid as usize];
                total_size = total_size.saturating_add(child.total_disk_size);
                total_count = total_count.saturating_add(child.file_count);
                if child.latest_mtime > latest_mtime {
                    latest_mtime = child.latest_mtime;
                }
            }

            self.nodes[idx].total_disk_size = total_size;
            self.nodes[idx].file_count = total_count;
            self.nodes[idx].latest_mtime = latest_mtime;

            self.sort_children(id);

            self.compute_top_exts(idx);
        }

        let scanned_root_bytes = self.nodes[self.root_id as usize].total_disk_size;
        let unaccounted = disk_used_bytes.saturating_sub(scanned_root_bytes);
        if unaccounted >= VIRTUAL_UNACCOUNTED_MIN_BYTES {
            let (name, display_name, risk_level, what_is_it, impact) = if is_elevated {
                (
                    "[NTFS 元数据与系统保护区]",
                    "NTFS 系统元数据与卷影保护区",
                    RiskLevel::Red,
                    "包含 NTFS 文件分配表 ($MFT)、变更日志 ($UsnJrnl) 及系统受保护存储区占用。",
                    "属于文件系统底层结构，界面与后端均已物理禁止清理。",
                )
            } else {
                (
                    "[未授权访问的系统目录]",
                    "未授权访问的系统目录（点击顶部提权可查看明细）",
                    RiskLevel::Unknown,
                    "当前处于非管理员降级模式，系统核心保护目录与卷影还原区暂无法读取明细。",
                    "不影响安全清理常规缓存；如需看清完整占用分布，可点击顶部按钮重新请求管理员权限。",
                )
            };

            let virt_id = self.add_node(
                Some(self.root_id),
                name,
                NodeKind::VirtualUnaccounted,
                unaccounted,
                0,
                false,
            );
            self.nodes[virt_id as usize].semantic = SemanticInfo {
                display_name: display_name.to_string(),
                vendor: Some("Windows 文件系统".to_string()),
                source: SemanticSource::SystemVirtual,
                risk_level,
                what_is_it: what_is_it.to_string(),
                impact_of_delete: impact.to_string(),
                migration_guide_slug: None,
                is_suspected_residual: false,
                rule_id: Some("virtual_unaccounted".to_string()),
                ai_advice_level: None,
            };
            self.nodes[self.root_id as usize].total_disk_size =
                scanned_root_bytes.saturating_add(unaccounted);
            self.sort_children(self.root_id);
        }

        // 汇总完成后释放临时小文件聚合内存
        self.aggs = Vec::new();
    }

    fn compute_top_exts(&mut self, idx: usize) {
        let mut ext_pairs: Vec<(u16, u64)> = self
            .aggs
            .get(idx)
            .map(|a| a.ext_bytes.clone())
            .unwrap_or_default();
        let small_total: u64 = ext_pairs.iter().map(|(_, s)| *s).sum();

        let denom = if small_total > 0 {
            small_total
        } else {
            // 无小文件时回退统计直接 LargeFile 子节点扩展名
            ext_pairs.clear();
            let children = self.nodes[idx].children.clone();
            let mut large_sum = 0u64;
            for cid in children {
                let child = &self.nodes[cid as usize];
                if child.kind == NodeKind::LargeFile {
                    let ext = child
                        .name
                        .rsplit_once('.')
                        .map(|(_, e)| e)
                        .unwrap_or("");
                    let ext_id = self.ext_interner.intern(ext);
                    if let Some(entry) = ext_pairs.iter_mut().find(|(id, _)| *id == ext_id) {
                        entry.1 = entry.1.saturating_add(child.total_disk_size);
                    } else {
                        ext_pairs.push((ext_id, child.total_disk_size));
                    }
                    large_sum = large_sum.saturating_add(child.total_disk_size);
                }
            }
            large_sum
        };

        if denom == 0 {
            self.nodes[idx].top_exts = [(0, 0); 3];
            return;
        }

        ext_pairs.sort_by(|a, b| b.1.cmp(&a.1));
        let mut top = [(0u16, 0u32); 3];
        for (slot, (ext_id, bytes)) in ext_pairs.into_iter().take(3).enumerate() {
            let permille = ((bytes as u128 * 1000) / denom as u128) as u32;
            top[slot] = (ext_id, permille);
        }
        self.nodes[idx].top_exts = top;
    }

    pub fn sort_children(&mut self, id: NodeId) {
        let mut children = std::mem::take(&mut self.nodes[id as usize].children);
        children.sort_by(|&a, &b| {
            self.nodes[b as usize]
                .total_disk_size
                .cmp(&self.nodes[a as usize].total_disk_size)
        });
        self.nodes[id as usize].children = children;
    }

    pub fn full_path(&self, id: NodeId) -> String {
        let mut segments = Vec::new();
        let mut cur = Some(id);
        while let Some(nid) = cur {
            let n = &self.nodes[nid as usize];
            segments.push(n.name.as_ref());
            cur = n.parent;
        }
        segments.reverse();
        if segments.is_empty() {
            return String::new();
        }
        let mut out = String::from(segments[0]);
        for seg in segments.into_iter().skip(1) {
            if !out.ends_with('\\') && !out.ends_with('/') {
                out.push('\\');
            }
            out.push_str(seg);
        }
        out
    }

    pub fn find_child_ci(&self, parent_id: NodeId, name: &str) -> Option<NodeId> {
        self.nodes[parent_id as usize]
            .children
            .iter()
            .copied()
            .find(|&cid| self.nodes[cid as usize].name.eq_ignore_ascii_case(name))
    }

    pub fn apply_recycle_delta(&mut self, target_id: NodeId, new_remaining_size: u64) -> u64 {
        let old_size = self.nodes[target_id as usize].total_disk_size;
        let freed = old_size.saturating_sub(new_remaining_size);
        if freed == 0 {
            return 0;
        }

        self.nodes[target_id as usize].total_disk_size = new_remaining_size;
        if new_remaining_size == 0 {
            if let Some(pid) = self.nodes[target_id as usize].parent {
                self.nodes[pid as usize].children.retain(|&c| c != target_id);
            }
        }

        let mut cur_parent = self.nodes[target_id as usize].parent;
        while let Some(pid) = cur_parent {
            self.nodes[pid as usize].total_disk_size =
                self.nodes[pid as usize].total_disk_size.saturating_sub(freed);
            self.sort_children(pid);
            cur_parent = self.nodes[pid as usize].parent;
        }

        // 将释放体积等额累加至 $Recycle.Bin 节点，保持同盘空间守恒
        if target_id != self.root_id {
            let rb_id = if let Some(existing) = self.find_child_ci(self.root_id, "$Recycle.Bin") {
                existing
            } else {
                let created = self.add_node(
                    Some(self.root_id),
                    "$Recycle.Bin",
                    NodeKind::Directory,
                    0,
                    0,
                    false,
                );
                self.nodes[created as usize].semantic = SemanticInfo {
                    display_name: "系统回收站暂存区".to_string(),
                    vendor: Some("Windows 系统".to_string()),
                    source: SemanticSource::L1Builtin,
                    risk_level: RiskLevel::RecycleBin,
                    what_is_it: "存放您刚移入回收站、但尚未彻底清空的文件。".to_string(),
                    impact_of_delete: "确认电脑正常使用几天无异常后，打开桌面回收站清空即可真正释放磁盘可用空间。".to_string(),
                    migration_guide_slug: None,
                    is_suspected_residual: false,
                    rule_id: Some("win_recycle_bin".to_string()),
                    ai_advice_level: None,
                };
                created
            };

            if target_id != rb_id {
                self.nodes[rb_id as usize].total_disk_size =
                    self.nodes[rb_id as usize].total_disk_size.saturating_add(freed);
                self.nodes[self.root_id as usize].total_disk_size = self.nodes
                    [self.root_id as usize]
                    .total_disk_size
                    .saturating_add(freed);
                self.sort_children(self.root_id);
            }
        }

        freed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{NodeKind, RiskLevel};

    #[test]
    fn test_small_file_aggregation_computes_top3_exts_and_keeps_large_file_nodes() {
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let dir = store.add_node(Some(root), "Downloads", NodeKind::Directory, 0, 100, false);

        // 5 个 < 1MB 小文件: .mp4 (400KB + 300KB = 700KB), .log (200KB), .tmp (80KB), .txt (20KB) -> 共 1000KB
        store.record_small_file(dir, "mp4", 400 * 1024, 110);
        store.record_small_file(dir, "mp4", 300 * 1024, 120);
        store.record_small_file(dir, "log", 200 * 1024, 130);
        store.record_small_file(dir, "tmp", 80 * 1024, 140);
        store.record_small_file(dir, "txt", 20 * 1024, 150);

        // 1 个 2MB 大文件
        let large_size = 2 * 1024 * 1024;
        let _large = store.add_node(
            Some(dir),
            "installer.iso",
            NodeKind::LargeFile,
            large_size,
            160,
            false,
        );

        store.finalize_rollup(1000 * 1024 + large_size, true);

        let dir_node = store.node(dir);
        assert_eq!(dir_node.children.len(), 1);
        assert_eq!(dir_node.total_disk_size, 1000 * 1024 + large_size);
        assert_eq!(dir_node.file_count, 6);
        assert_eq!(dir_node.latest_mtime, 160);

        // Top 3 小文件扩展名应按占比降序: mp4 (700‰), log (200‰), tmp (80‰)
        assert_eq!(store.ext_name(dir_node.top_exts[0].0), "mp4");
        assert_eq!(dir_node.top_exts[0].1, 700);
        assert_eq!(store.ext_name(dir_node.top_exts[1].0), "log");
        assert_eq!(dir_node.top_exts[1].1, 200);
        assert_eq!(store.ext_name(dir_node.top_exts[2].0), "tmp");
        assert_eq!(dir_node.top_exts[2].1, 80);
    }

    #[test]
    fn test_finalize_rollup_mounts_virtual_unaccounted_when_gap_ge_256mb() {
        let gib = 1024 * 1024 * 1024u64;
        let mib = 1024 * 1024u64;

        let mut store_small_gap = TreeStore::new("C:\\");
        let root_a = store_small_gap.root_id();
        store_small_gap.add_node(Some(root_a), "Data", NodeKind::LargeFile, 10 * gib, 100, false);
        store_small_gap.finalize_rollup(10 * gib + 100 * mib, true);
        assert!(!store_small_gap
            .node(root_a)
            .children
            .iter()
            .any(|&cid| store_small_gap.node(cid).kind == NodeKind::VirtualUnaccounted));

        let mut store_big_gap = TreeStore::new("C:\\");
        let root_b = store_big_gap.root_id();
        store_big_gap.add_node(Some(root_b), "Data", NodeKind::LargeFile, 10 * gib, 100, false);
        store_big_gap.finalize_rollup(10 * gib + 300 * mib, false);
        let virt_id = store_big_gap
            .node(root_b)
            .children
            .iter()
            .copied()
            .find(|&cid| store_big_gap.node(cid).kind == NodeKind::VirtualUnaccounted)
            .expect("VirtualUnaccounted node should be mounted");
        assert_eq!(store_big_gap.node(virt_id).total_disk_size, 300 * mib);
        assert_eq!(
            store_big_gap.node(virt_id).semantic.risk_level,
            RiskLevel::Unknown
        );
    }

    #[test]
    fn test_apply_recycle_delta_conserves_total_root_size() {
        let gb = 1024 * 1024 * 1024u64;
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let cache = store.add_node(Some(users), "TempCache", NodeKind::Directory, 0, 10, false);
        store.add_node(
            Some(cache),
            "big.bin",
            NodeKind::LargeFile,
            4800 * 1024 * 1024,
            10,
            false,
        );
        let rb = store.add_node(Some(root), "$Recycle.Bin", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(rb), "old.dat", NodeKind::LargeFile, gb, 10, false);

        let total_used = 4800 * 1024 * 1024 + gb;
        store.finalize_rollup(total_used, true);
        assert_eq!(store.node(root).total_disk_size, total_used);

        let remaining_locked = 120 * 1024 * 1024u64;
        let freed = store.apply_recycle_delta(cache, remaining_locked);
        assert_eq!(freed, 4800 * 1024 * 1024 - remaining_locked);
        assert_eq!(store.node(cache).total_disk_size, remaining_locked);
        assert_eq!(store.node(users).total_disk_size, remaining_locked);
        assert_eq!(store.node(rb).total_disk_size, gb + freed);
        assert_eq!(store.node(root).total_disk_size, total_used);
    }
}
