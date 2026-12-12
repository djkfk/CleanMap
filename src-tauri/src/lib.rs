use std::sync::Arc;

pub mod audit;
pub mod classifier;
pub mod cleaner;
pub mod commands;
pub mod models;
pub mod privilege;
pub mod scanner;
pub mod store;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = Arc::new(commands::AppState::default());
    tauri::Builder::default()
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            commands::get_app_context,
            commands::request_elevation_restart,
            commands::start_scan,
            commands::cancel_scan,
            commands::get_treemap_viewport,
            commands::get_node_detail,
            commands::get_all_green_candidates,
            commands::precheck_cleanup,
            commands::execute_recycle_cleanup,
            commands::recycle_single_yellow_node,
            commands::open_in_explorer,
            commands::open_system_tool,
            commands::get_cleanup_history,
            commands::get_ai_config,
            commands::save_ai_config,
            commands::test_ai_connection,
            commands::get_node_sanitized_features,
            commands::analyze_node_with_ai,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ClearMap");
}
