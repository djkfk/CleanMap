pub mod commands;
pub mod models;
pub mod privilege;
pub mod scanner;
pub mod store;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::get_app_context,
            commands::request_elevation_restart,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ClearMap");
}
