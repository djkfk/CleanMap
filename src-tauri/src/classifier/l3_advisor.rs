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
            store.add_node(Some(temp), &format!("sub_{i}"), NodeKind::Directory, 1024, 10, false);
        }
        store.finalize_rollup(20 * 1024, true);

        let features = build_sanitized_features(&store, temp, &anchors);
        assert!(!features.masked_rel_path.contains("AliceRealName"));
        assert_eq!(features.masked_rel_path, "%LOCALAPPDATA%/Acme/Temp");
        assert!(features.child_dir_names.len() <= 15);
    }
}
