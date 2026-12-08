use crate::models::NodeKind;
use crate::store::{NodeId, TreeStore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedAnchor {
    pub app_kind: &'static str, // "wechat_x" | "wechat_classic" | "ntqq" | "qq_classic"
    pub anchor_key: &'static str,
    pub root_node_id: NodeId,
    pub root_path_norm: String,
}

fn has_child_dir(store: &TreeStore, parent: NodeId, name: &str) -> bool {
    store
        .find_child_ci(parent, name)
        .map(|cid| store.node(cid).kind == NodeKind::Directory)
        .unwrap_or(false)
}

pub fn detect_app_fingerprints(store: &TreeStore) -> Vec<DetectedAnchor> {
    let mut found = Vec::new();

    for node in store.nodes() {
        if node.kind != NodeKind::Directory {
            continue;
        }
        let id = node.id;

        // 1. 新版微信 (xwechat_files 或自定义位置): 含 all_users 且存在某子目录同时含 db_storage 与 msg
        let has_all_users_lower = store
            .node(id)
            .children
            .iter()
            .any(|&cid| store.node(cid).kind == NodeKind::Directory && store.node(cid).name.as_ref() == "all_users");
        let has_xwechat_account = store.node(id).children.iter().any(|&cid| {
            store.node(cid).kind == NodeKind::Directory
                && has_child_dir(store, cid, "db_storage")
                && has_child_dir(store, cid, "msg")
        });
        if (has_all_users_lower || node.name.eq_ignore_ascii_case("xwechat_files")) && has_xwechat_account {
            found.push(DetectedAnchor {
                app_kind: "wechat_x",
                anchor_key: "FP_WECHAT_X",
                root_node_id: id,
                root_path_norm: store.full_path(id).to_ascii_lowercase(),
            });
            continue;
        }

        // 2. 经典版微信 (WeChat Files 或自定义位置): 含 All Users + Applet 或某子目录同时含 MsgAttach 与 FileStorage
        let has_classic_markers = (has_child_dir(store, id, "All Users") && has_child_dir(store, id, "Applet"))
            || store.node(id).children.iter().any(|&cid| {
                store.node(cid).kind == NodeKind::Directory
                    && has_child_dir(store, cid, "FileStorage")
                    && (has_child_dir(store, cid, "Msg")
                        || store
                            .find_child_ci(cid, "FileStorage")
                            .map(|fs| has_child_dir(store, fs, "MsgAttach"))
                            .unwrap_or(false))
            });
        if has_classic_markers && !has_xwechat_account {
            found.push(DetectedAnchor {
                app_kind: "wechat_classic",
                anchor_key: "FP_WECHAT_CLASSIC",
                root_node_id: id,
                root_path_norm: store.full_path(id).to_ascii_lowercase(),
            });
            continue;
        }

        // 3. 新版 NTQQ: 存在某子目录同时含 nt_db 与 nt_data
        let has_ntqq_account = store.node(id).children.iter().any(|&cid| {
            store.node(cid).kind == NodeKind::Directory
                && has_child_dir(store, cid, "nt_db")
                && has_child_dir(store, cid, "nt_data")
        });
        if has_ntqq_account || node.name.eq_ignore_ascii_case("nt_qq") {
            found.push(DetectedAnchor {
                app_kind: "ntqq",
                anchor_key: "FP_NTQQ",
                root_node_id: id,
                root_path_norm: store.full_path(id).to_ascii_lowercase(),
            });
            continue;
        }

        // 4. 经典版 QQ (Tencent Files): All Users\QQ
        let has_classic_qq = store
            .find_child_ci(id, "All Users")
            .map(|au| has_child_dir(store, au, "QQ"))
            .unwrap_or(false);
        if has_classic_qq {
            found.push(DetectedAnchor {
                app_kind: "qq_classic",
                anchor_key: "FP_QQ_CLASSIC",
                root_node_id: id,
                root_path_norm: store.full_path(id).to_ascii_lowercase(),
            });
        }
    }

    found
}
