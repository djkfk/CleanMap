use crate::models::AppContext;
use crate::privilege;

#[tauri::command]
pub fn get_app_context() -> AppContext {
    AppContext {
        is_elevated: privilege::is_process_elevated(),
        drives: privilege::list_fixed_drives_with_recycle(),
    }
}

#[tauri::command]
pub fn request_elevation_restart(app: tauri::AppHandle) -> Result<bool, String> {
    if privilege::is_process_elevated() {
        return Ok(true);
    }
    let relaunched = privilege::try_relaunch_elevated()?;
    if relaunched {
        app.exit(0);
    }
    Ok(relaunched)
}
