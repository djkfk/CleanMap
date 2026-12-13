use crate::models::{
    BreadcrumbItem, NodeKind, RiskLevel, ViewportBlock, ViewportPayload, YellowAction,
};
use crate::store::{NodeId, TreeStore};

pub fn build_semantic_viewport(store: &TreeStore, focus_id: NodeId) -> ViewportPayload {
    let valid_focus = if (focus_id as usize) < store.len() {
        focus_id
    } else {
        store.root_id()
    };

    let focus_node = store.node(valid_focus);
    let total_focus_bytes = focus_node.total_disk_size;
    let mut blocks = Vec::with_capacity(focus_node.children.len());

    for &cid in &focus_node.children {
        let child = store.node(cid);
        if child.total_disk_size == 0 {
            continue;
        }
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

        blocks.push(ViewportBlock {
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
    use crate::models::{NodeKind, RiskLevel, SemanticSource};
    use crate::store::TreeStore;

    #[test]
    fn test_viewport_shows_direct_real_hierarchy_and_supports_drill_down() {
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

        // 根目录严格展示真实一级目录 Users 与 Windows，不拆碎也不隐藏 Users
        let root_vp = build_semantic_viewport(&store, root);
        assert_eq!(root_vp.blocks.len(), 2);
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == users && b.name == "Users" && b.can_drill_down));
        assert!(root_vp
            .blocks
            .iter()
            .any(|b| b.node_id == win && b.risk_level == RiskLevel::Red));

        // 下钻 Users 后看到真实用户目录 Admin
        let users_vp = build_semantic_viewport(&store, users);
        assert_eq!(users_vp.blocks.len(), 1);
        assert_eq!(users_vp.blocks[0].node_id, admin);
        assert_eq!(users_vp.breadcrumbs.len(), 2);

        // 下钻 Windows 看到 WinSxS 与绿色 Temp
        let win_vp = build_semantic_viewport(&store, win);
        assert!(win_vp.blocks.iter().any(|b| b.node_id == winsxs));
        assert!(win_vp
            .blocks
            .iter()
            .any(|b| b.node_id == wtemp && b.risk_level == RiskLevel::Green));

        // 下钻 Default 看到绿色 Cache
        let def_vp = build_semantic_viewport(&store, def);
        assert!(def_vp
            .blocks
            .iter()
            .any(|b| b.node_id == cache && b.risk_level == RiskLevel::Green));
    }

    #[test]
    fn test_viewport_reflects_l3_ai_display_name_and_risk_at_real_level() {
        let mut store = TreeStore::new("C:\\");
        let root = store.root_id();
        let solo = store.add_node(Some(root), "SoloUnknownApp", NodeKind::Directory, 0, 10, false);
        store.add_node(Some(solo), "s.bin", NodeKind::LargeFile, 2_000_000_000, 10, false);
        store.finalize_rollup(2_000_000_000, true);

        store.node_mut(solo).semantic.source = SemanticSource::L3Ai;
        store.node_mut(solo).semantic.display_name = "独立软件着色器缓存".to_string();
        store.node_mut(solo).semantic.risk_level = RiskLevel::Yellow {
            action: YellowAction::ConfirmRecycle,
        };

        let root_vp = build_semantic_viewport(&store, root);
        assert_eq!(root_vp.blocks.len(), 1);
        assert_eq!(root_vp.blocks[0].display_name, "独立软件着色器缓存");
        assert_eq!(
            root_vp.blocks[0].risk_level,
            RiskLevel::Yellow {
                action: YellowAction::ConfirmRecycle
            }
        );
    }
}
