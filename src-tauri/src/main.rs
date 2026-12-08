#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let elevated = clearmap_lib::privilege::is_process_elevated();

    // Release 版首次启动且未携带 --degraded 时尝试 UAC 提权；
    // 用户点击“否”取消 (Ok(false)) 时不退出，直接以当前进程降级启动。
    if !cfg!(debug_assertions) && clearmap_lib::privilege::should_auto_elevate(&args, elevated) {
        if let Ok(true) = clearmap_lib::privilege::try_relaunch_elevated() {
            return;
        }
    }

    if elevated {
        let _ = clearmap_lib::privilege::enable_backup_privilege();
    }

    clearmap_lib::run();
}
