use crate::models::AppContext;

#[tauri::command]
pub fn get_app_context() -> AppContext {
    AppContext {
        is_elevated: false,
        drives: Vec::new(),
    }
}
