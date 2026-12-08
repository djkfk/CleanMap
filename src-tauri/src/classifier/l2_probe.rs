#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use crate::models::{NodeKind, RiskLevel, YellowAction};
    use crate::store::TreeStore;
    use std::path::Path;

    #[test]
    fn test_probe_pe_version_info_reads_notepad_exe() {
        let info = probe_pe_version_info(Path::new(r"C:\Windows\System32\notepad.exe"))
            .expect("notepad.exe should have PE version info");
        assert!(info.company_name.as_deref().unwrap_or("").contains("Microsoft"));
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
}
