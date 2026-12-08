use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use tauri::{Emitter, State};

use crate::models::{AppContext, ScanCompletedPayload};
use crate::privilege;
use crate::scanner::win32::Win32ParallelScanner;
use crate::scanner::DiskScanner;
use crate::store::TreeStore;

pub struct AppState {
    pub tree: RwLock<Option<TreeStore>>,
    pub next_scan_id: AtomicU64,
    pub active_cancel: Mutex<Option<(u64, Arc<AtomicBool>)>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            tree: RwLock::new(None),
            next_scan_id: AtomicU64::new(1),
            active_cancel: Mutex::new(None),
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StartScanResult {
    pub scan_id: u64,
}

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

#[tauri::command]
pub fn start_scan(
    root_path: String,
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<StartScanResult, String> {
    let scan_id = state.next_scan_id.fetch_add(1, Ordering::Relaxed);
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = state.active_cancel.lock();
        if let Some((_, old_cancel)) = active.take() {
            old_cancel.store(true, Ordering::Relaxed);
        }
        *active = Some((scan_id, Arc::clone(&cancel)));
    }

    let app_handle = app.clone();
    let app_state = Arc::clone(state.inner());
    std::thread::spawn(move || {
        let start = Instant::now();
        let scanner = Win32ParallelScanner {
            scan_id,
            ..Default::default()
        };
        let app_for_progress = app_handle.clone();
        let res = scanner.scan(
            &root_path,
            Arc::clone(&cancel),
            Box::new(move |payload| {
                let _ = app_for_progress.emit("scan:progress", payload);
            }),
        );

        if let Ok(tree) = res {
            let root_node_id = tree.root_id();
            let total_scanned_bytes = tree.node(root_node_id).total_disk_size;
            let total_files = tree.node(root_node_id).file_count;
            {
                let mut tree_lock = app_state.tree.write();
                *tree_lock = Some(tree);
            }
            let _ = app_handle.emit(
                "scan:completed",
                ScanCompletedPayload {
                    scan_id,
                    root_node_id,
                    total_scanned_bytes,
                    total_files,
                    duration_ms: start.elapsed().as_millis() as u64,
                    l1_matched_count: 0,
                    l1_coverage_percent: 0,
                },
            );
        }
    });

    Ok(StartScanResult { scan_id })
}

#[tauri::command]
pub fn cancel_scan(scan_id: u64, state: State<'_, Arc<AppState>>) {
    let active = state.active_cancel.lock();
    if let Some((cur_id, cancel)) = active.as_ref() {
        if *cur_id == scan_id || scan_id == 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}
