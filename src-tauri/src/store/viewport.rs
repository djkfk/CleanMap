use crate::models::{
    BreadcrumbItem, NodeKind, RiskLevel, SemanticSource, ViewportBlock, ViewportPayload,
    YellowAction,
};
use crate::store::{NodeId, TreeStore};

const MAX_PENETRATE_DEPTH: usize = 6;

fn is_known_container_name(store: &TreeStore, id: NodeId) -> bool {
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

fn has_l1_descendant(store: &TreeStore, id: NodeId) -> bool {
    let mut stack: Vec<NodeId> = store.node(id).children.clone();
    while let Some(cur) = stack.pop() {
        let n = store.node(cur);
        if matches!(
            n.semantic.source,
            SemanticSource::L1Builtin
                | SemanticSource::L1Fingerprint
                | SemanticSource::SystemVirtual
        ) {
            return true;
        }
        for &cid in &n.children {
            stack.push(cid);
        }
    }
    false
}

fn is_transparent_container_name(store: &TreeStore, id: NodeId) -> bool {
    let node = store.node(id);
    if node.kind != NodeKind::Directory || node.children.is_empty() {
        return false;
    }
    match node.semantic.source {
        SemanticSource::Unclassified => {
            // 任何 Unclassified 且占用>=1%的非叶子纯路径中间层在根/容器视图自动穿透直达业务单元
            let _ = is_known_container_name(store, id);
            true
        }
        SemanticSource::L3Ai => is_known_container_name(store, id) || has_l1_descendant(store, id),
        _ => false,
    }
}

fn collect_flattened_blocks(
    store: &TreeStore,
    focus_total_bytes: u64,
    dir_id: NodeId,
    depth: usize,
    out: &mut Vec<ViewportBlock>,
) {
    let children = &store.node(dir_id).children;
    for &cid in children {
        let child = store.node(cid);
        if child.total_disk_size == 0 {
            continue;
        }

        let meets_ratio = focus_total_bytes == 0
            || (child.total_disk_size as u128 * 100 >= focus_total_bytes as u128);

        if depth < MAX_PENETRATE_DEPTH && meets_ratio && is_transparent_container_name(store, cid) {
            let children_sum: u64 = child
                .children
                .iter()
                .map(|&gc| store.node(gc).total_disk_size)
                .sum();
            let direct_small = child.total_disk_size.saturating_sub(children_sum);
            collect_flattened_blocks(store, focus_total_bytes, cid, depth + 1, out);

            // 若中间容器自身直属零碎小文件占比不可忽略，保留容器自身直属文件份额确保总面积守恒
            // 直属文件拆分块强制锁为 Unknown，防止用户误把父容器整夹（含被穿透子目录）移入回收站
            if direct_small > 0 {
                out.push(ViewportBlock {
                    node_id: cid,
                    name: child.name.to_string(),
                    display_name: format!("{} (直属文件)", child.name),
                    vendor: None,
                    kind: child.kind,
                    disk_size: direct_small,
                    risk_level: RiskLevel::Unknown,
                    can_drill_down: !child.children.is_empty(),
                    is_reparse_point: child.is_reparse_point,
                    has_migration_guide: false,
                });
            }
        } else {
            let display_name = if child.semantic.display_name.is_empty() {
                child.name.to_string()
            } else {
                child.semantic.display_name.clone()
            };
            let has_migration_guide = matches!(
                child.semantic.risk_level,
                RiskLevel::Yellow {
                    action: YellowAction::GuideOnly
                }
            ) && child.semantic.migration_guide_slug.is_some();

            out.push(ViewportBlock {
                node_id: cid,
                name: child.name.to_string(),
                display_name,
                vendor: child.semantic.vendor.clone(),
                kind: child.kind,
                disk_size: child.total_disk_size,
                risk_level: child.semantic.risk_level,
                can_drill_down: child.kind == NodeKind::Directory && !child.children.is_empty(),
                is_reparse_point: child.is_reparse_point,
                has_migration_guide,
            });
        }
    }
}

pub fn build_semantic_viewport(store: &TreeStore, focus_id: NodeId) -> ViewportPayload {
    let valid_focus = if (focus_id as usize) < store.len() {
        focus_id
    } else {
        store.root_id()
    };

    let total_focus_bytes = store.node(valid_focus).total_disk_size;
    let mut blocks = Vec::new();
    collect_flattened_blocks(store, total_focus_bytes, valid_focus, 0, &mut blocks);
    blocks.sort_by(|a, b| b.disk_size.cmp(&a.disk_size));

    let mut breadcrumbs = Vec::new();
    let mut cur = Some(valid_focus);
    while let Some(id) = cur {
        let n = store.node(id);
        let label = if id == store.root_id() {
            format!("{} 根目录", n.name.trim_end_matches('\\'))
        } else if !n.semantic.display_name.is_empty() {
            n.semantic.display_name.clone()
        } else {
            n.name.to_string()
        };
        breadcrumbs.push(BreadcrumbItem { node_id: id, label });
        cur = n.parent;
    }
    breadcrumbs.reverse();

    ViewportPayload {
        focus_node_id: valid_focus,
        total_focus_bytes,
        breadcrumbs,
        blocks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::classifier::l1_rules::{apply_l1_classification, load_and_merge_rules};
    use crate::models::{NodeKind, RiskLevel};
    use crate::store::TreeStore;

    #[test]
    fn test_viewport_penetrates_appdata_containers_and_caps_semantic_units() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let engine = load_and_merge_rules(builtin, None).unwrap();
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");

        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let admin = store.add_node(Some(users), "Admin", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(admin), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let ms = store.add_node(Some(local), "Microsoft", NodeKind::Directory, 0, 10, false);
        let edge = store.add_node(Some(ms), "Edge", NodeKind::Directory, 0, 10, false);
        let ud = store.add_node(Some(edge), "User Data", NodeKind::Directory, 0, 10, false);
        let def = store.add_node(Some(ud), "Default", NodeKind::Directory, 0, 10, false);
        let cache = store.add_node(Some(def), "Cache", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(cache), "f1.bin", NodeKind::LargeFile, 4_000_000_000, 10, false);

        let win = store.add_node(Some(root), "Windows", NodeKind::Directory, 0, 10, false);
        let winsxs = store.add_node(Some(win), "WinSxS", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(winsxs), "s.dll", NodeKind::LargeFile, 8_000_000_000, 10, false);
        let wtemp = store.add_node(Some(win), "Temp", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(wtemp), "t.tmp", NodeKind::LargeFile, 2_000_000_000, 10, false);

        store.finalize_rollup(14_000_000_000, true);
        apply_l1_classification(&mut store, &engine, &anchors);

        let root_vp = build_semantic_viewport(&store, root);
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == ud && b.risk_level == RiskLevel::Red));
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == win && b.risk_level == RiskLevel::Red));

        let win_vp = build_semantic_viewport(&store, win);
        assert!(win_vp.blocks.iter().any(|b| b.node_id == winsxs));
        assert!(win_vp
            .blocks
            .iter()
            .any(|b| b.node_id == wtemp && b.risk_level == RiskLevel::Green));

        let ud_vp = build_semantic_viewport(&store, ud);
        assert!(ud_vp
            .blocks
            .iter()
            .any(|b| b.node_id == cache && b.risk_level == RiskLevel::Green));
    }

    #[test]
    fn test_viewport_keeps_penetrating_l3_parent_container_with_l1_descendants() {
        let builtin = include_str!("../../../rules/builtin_rules.json");
        let engine = load_and_merge_rules(builtin, None).unwrap();
        let anchors = AnchorMap::for_path_for_test(r"C:\Users\Admin");

        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let users = store.add_node(Some(root), "Users", NodeKind::Directory, 0, 10, false);
        let admin = store.add_node(Some(users), "Admin", NodeKind::Directory, 0, 10, false);
        let appdata = store.add_node(Some(admin), "AppData", NodeKind::Directory, 0, 10, false);
        let local = store.add_node(Some(appdata), "Local", NodeKind::Directory, 0, 10, false);
        let ms = store.add_node(Some(local), "Microsoft", NodeKind::Directory, 0, 10, false);
        let edge = store.add_node(Some(ms), "Edge", NodeKind::Directory, 0, 10, false);
        let ud = store.add_node(Some(edge), "User Data", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(ud), "data.bin", NodeKind::LargeFile, 4_000_000_000, 10, false);

        // 纯未知独立软件目录（子树无 L1 节点）
        let solo = store.add_node(Some(local), "SoloUnknownApp", NodeKind::Directory, 0, 10, false);
        let solo_sub = store.add_node(Some(solo), "shaders", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(solo_sub), "s.bin", NodeKind::LargeFile, 2_000_000_000, 10, false);

        store.finalize_rollup(6_000_000_000, true);
        apply_l1_classification(&mut store, &engine, &anchors);

        // 将含 L1 子节点的父容器 Edge 与无 L1 子节点的 SoloUnknownApp 都标记为 L3Ai
        store.node_mut(edge).semantic.source = SemanticSource::L3Ai;
        store.node_mut(edge).semantic.display_name = "Edge 容器".to_string();

        store.node_mut(solo).semantic.source = SemanticSource::L3Ai;
        store.node_mut(solo).semantic.display_name = "独立软件着色器缓存".to_string();
        store.node_mut(solo).semantic.risk_level = RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        };

        let root_vp = build_semantic_viewport(&store, root);
        // Edge 内含 L1 Red User Data，必须继续穿透展示 User Data，不得被 Edge 吞没
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == ud && b.risk_level == RiskLevel::Red));
        // SoloUnknownApp 无 L1 子树，经 L3Ai 定性后应正常封顶为一个语义块
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == solo && b.display_name == "独立软件着色器缓存"));
    }

    #[test]
    fn test_viewport_never_emits_deletable_direct_files_for_l3_container() {
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let def_dir = store.add_node(Some(root), "Default", NodeKind::Directory, 0, 10, false);
        let child = store.add_node(Some(def_dir), "ImportantChild", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(child), "big.bin", NodeKind::LargeFile, 2_000_000_000, 10, false);
        // 容器自身有直属小文件
        store.record_small_file(def_dir, "log", 500_000_000, 10);
        store.finalize_rollup(2_500_000_000, true);

        store.node_mut(def_dir).semantic.source = SemanticSource::L3Ai;
        store.node_mut(def_dir).semantic.risk_level = RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        };

        let vp = build_semantic_viewport(&store, root);
        for blk in &vp.blocks {
            if blk.display_name.contains("(直属文件)") {
                assert_eq!(
                    blk.risk_level,
                    RiskLevel::Unknown,
                    "直属文件拆分块绝不允许携带可删除风险等级"
                );
            }
        }
    }
}
