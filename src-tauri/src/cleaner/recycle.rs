use std::cell::RefCell;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::core::{implement, HRESULT, PCWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
};

use crate::classifier::anchor::AnchorMap;
use crate::cleaner::guard::{
    assert_not_hardcoded_forbidden, assert_not_reparse_point_live, resolve_full_path_win32,
    GuardError,
};
use crate::cleaner::precheck::CleanerError;
use crate::privilege::to_wide_null;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecycleOutcome {
    pub freed_bytes: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_denied_bytes: u64,
    pub moved_items_count: usize,
    pub skipped_notes: Vec<String>,
}

#[implement(IFileOperationProgressSink)]
struct RecycleProgressSink {
    last_hr: RefCell<HRESULT>,
}

impl RecycleProgressSink {
    fn new() -> Self {
        Self {
            last_hr: RefCell::new(HRESULT(0)),
        }
    }
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for RecycleProgressSink_Impl {
    fn StartOperations(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _hrresult: HRESULT) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreRenameItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psznewname: &PCWSTR,
        _hrrename: HRESULT,
        _psinewlycreated: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
        _hrmove: HRESULT,
        _psinewlycreated: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
        _hrcopy: HRESULT,
        _psinewlycreated: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PreDeleteItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _dwflags: u32,
        _psiitem: Option<&IShellItem>,
        hrdelete: HRESULT,
        _psinewlycreated: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        if hrdelete.is_err() {
            *self.last_hr.borrow_mut() = hrdelete;
        }
        Ok(())
    }
    fn PreNewItem(
        &self,
        _dwflags: u32,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _dwflags: u32,
        _psidestinationfolder: Option<&IShellItem>,
        _psznewname: &PCWSTR,
        _psztemplatename: &PCWSTR,
        _dwfileattributes: u32,
        _hrnew: HRESULT,
        _psinewitem: Option<&IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _iworktotal: u32, _iworksofar: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

pub fn measure_live_path_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let mut sum = 0u64;
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    for entry in rd.flatten() {
        sum = sum.saturating_add(measure_live_path_bytes(&entry.path()));
    }
    sum
}

fn try_recycle_single_item_com(path_str: &str) -> Result<(), HRESULT> {
    let path_w = to_wide_null(path_str);
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path_w.as_ptr()), None)
            .map_err(|e| e.code())?;
        let file_op: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| e.code())?;
        let flags = FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
        file_op.SetOperationFlags(flags).map_err(|e| e.code())?;

        let sink_impl = RecycleProgressSink::new();
        let sink: IFileOperationProgressSink = sink_impl.into();
        let cookie = file_op.Advise(&sink).map_err(|e| e.code())?;

        let _ = file_op.DeleteItem(&item, None);
        let perf_res = file_op.PerformOperations();
        let _ = file_op.Unadvise(cookie);

        if let Err(err) = perf_res {
            return Err(err.code());
        }
        if file_op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false) {
            return Err(HRESULT::from_win32(ERROR_SHARING_VIOLATION.0));
        }
    }
    Ok(())
}

fn classify_skipped_file(path: &Path, hr: HRESULT, size: u64, outcome: &mut RecycleOutcome) {
    let hr_sharing = HRESULT::from_win32(ERROR_SHARING_VIOLATION.0);
    let hr_lock = HRESULT::from_win32(ERROR_LOCK_VIOLATION.0);
    let hr_denied = HRESULT::from_win32(ERROR_ACCESS_DENIED.0);
    let copy_engine_sharing = HRESULT(0x80270009u32 as i32);

    let is_denied = hr == hr_denied
        || fs::OpenOptions::new()
            .write(true)
            .open(path)
            .err()
            .and_then(|e| e.raw_os_error())
            == Some(ERROR_ACCESS_DENIED.0 as i32);

    if hr == hr_sharing || hr == hr_lock || hr == copy_engine_sharing || !is_denied {
        outcome.skipped_locked_bytes = outcome.skipped_locked_bytes.saturating_add(size);
        if outcome.skipped_notes.len() < 10 {
            outcome
                .skipped_notes
                .push(format!("占用跳过: {}", path.display()));
        }
    } else {
        outcome.skipped_denied_bytes = outcome.skipped_denied_bytes.saturating_add(size);
        if outcome.skipped_notes.len() < 10 {
            outcome
                .skipped_notes
                .push(format!("权限保护跳过: {}", path.display()));
        }
    }
}

fn recycle_recursive_split(path: &Path, anchors: &AnchorMap, outcome: &mut RecycleOutcome) {
    let p_str = path.to_string_lossy().to_string();
    if assert_not_hardcoded_forbidden(&p_str, anchors).is_err() {
        return;
    }
    if assert_not_reparse_point_live(&p_str).is_err() {
        return;
    }

    let before_size = measure_live_path_bytes(path);
    match try_recycle_single_item_com(&p_str) {
        Ok(()) if !path.exists() => {
            outcome.freed_bytes = outcome.freed_bytes.saturating_add(before_size);
            outcome.moved_items_count += 1;
        }
        Err(hr) => {
            if path.is_dir() {
                if let Ok(rd) = fs::read_dir(path) {
                    for entry in rd.flatten() {
                        recycle_recursive_split(&entry.path(), anchors, outcome);
                    }
                    // 若子项清空后父空目录尚在，尝试将空目录自身移入回收站
                    if path.exists() && fs::read_dir(path).map(|mut r| r.next().is_none()).unwrap_or(false) {
                        let _ = try_recycle_single_item_com(&p_str);
                    }
                }
            } else if path.exists() {
                classify_skipped_file(path, hr, before_size, outcome);
            }
        }
        Ok(()) => {
            // COM 返回 Ok 但路径仍存在（部分占用导致目录未能整夹移走）
            if path.is_dir() {
                if let Ok(rd) = fs::read_dir(path) {
                    for entry in rd.flatten() {
                        recycle_recursive_split(&entry.path(), anchors, outcome);
                    }
                    if path.exists() && fs::read_dir(path).map(|mut r| r.next().is_none()).unwrap_or(false) {
                        let _ = try_recycle_single_item_com(&p_str);
                    }
                }
            } else if path.exists() {
                let after = measure_live_path_bytes(path);
                outcome.freed_bytes = outcome
                    .freed_bytes
                    .saturating_add(before_size.saturating_sub(after));
                if after > 0 {
                    classify_skipped_file(
                        path,
                        HRESULT::from_win32(ERROR_SHARING_VIOLATION.0),
                        after,
                        outcome,
                    );
                }
            }
        }
    }
}

pub fn recycle_paths_two_phase<F>(
    paths: &[String],
    anchors: &AnchorMap,
    mut on_progress: F,
) -> Result<RecycleOutcome, CleanerError>
where
    F: FnMut(usize, usize, &str, u64),
{
    if paths.is_empty() {
        return Err(CleanerError::EmptySelection);
    }

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let mut outcome = RecycleOutcome::default();
    let total = paths.len();

    for (idx, raw) in paths.iter().enumerate() {
        let resolved = match assert_not_hardcoded_forbidden(raw, anchors) {
            Ok(p) => p,
            Err(err) => {
                unsafe { CoUninitialize() };
                return Err(CleanerError::GuardBlocked(err.to_string()));
            }
        };

        if let Err(GuardError::ReparsePointForbidden(p)) = assert_not_reparse_point_live(&resolved) {
            if outcome.skipped_notes.len() < 10 {
                outcome
                    .skipped_notes
                    .push(format!("重解析点已跳过: {p}"));
            }
            continue;
        }

        let target_path = Path::new(&resolved);
        if !target_path.exists() {
            continue;
        }

        on_progress(idx + 1, total, &resolved, outcome.freed_bytes);

        let before = measure_live_path_bytes(target_path);
        match try_recycle_single_item_com(&resolved) {
            Ok(()) if !target_path.exists() => {
                outcome.freed_bytes = outcome.freed_bytes.saturating_add(before);
                outcome.moved_items_count += 1;
            }
            _ => {
                // 第二阶段：遇锁或部分失败自动逐级拆解，移入所有未锁项并跳过被锁文件
                if target_path.is_dir() {
                    if let Ok(rd) = fs::read_dir(target_path) {
                        for entry in rd.flatten() {
                            recycle_recursive_split(&entry.path(), anchors, &mut outcome);
                        }
                        if target_path.exists()
                            && fs::read_dir(target_path)
                                .map(|mut r| r.next().is_none())
                                .unwrap_or(false)
                        {
                            let _ = try_recycle_single_item_com(&resolved);
                        }
                    }
                } else if target_path.exists() {
                    classify_skipped_file(
                        target_path,
                        HRESULT::from_win32(ERROR_SHARING_VIOLATION.0),
                        before,
                        &mut outcome,
                    );
                }
            }
        }
    }

    unsafe {
        CoUninitialize();
    }

    Ok(outcome)
}

pub fn build_explorer_select_arg(raw_path: &str) -> Result<String, GuardError> {
    let resolved = resolve_full_path_win32(raw_path)?;
    if resolved.contains('"')
        || resolved.contains('\r')
        || resolved.contains('\n')
        || resolved.contains('\0')
    {
        return Err(GuardError::InvalidPath(raw_path.to_string()));
    }
    Ok(format!(r#"/select,"{resolved}""#))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn test_recycle_moves_temp_file_and_skips_locked_file() {
        let base = std::env::temp_dir().join(format!("clearmap_rec_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let free_file = base.join("free.tmp");
        let locked_file = base.join("locked.tmp");
        std::fs::write(&free_file, vec![b'F'; 64 * 1024]).unwrap();
        std::fs::write(&locked_file, vec![b'L'; 64 * 1024]).unwrap();

        let _lock_guard = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_file)
            .expect("open locked.tmp exclusively");

        let anchors = AnchorMap::for_test("C:");
        let outcome =
            recycle_paths_two_phase(&[base.to_string_lossy().to_string()], &anchors, |_, _, _, _| {})
                .expect("recycle should handle locked file without panic");

        assert!(!free_file.exists(), "free.tmp should have been moved to recycle bin");
        assert!(locked_file.exists(), "locked.tmp must remain untouched");
        assert!(outcome.freed_bytes > 0);
        assert!(outcome.skipped_locked_bytes > 0);

        drop(_lock_guard);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_explorer_select_args_escape_spaces_and_commas() {
        let arg = build_explorer_select_arg(r"C:\Users\My Name\file, v1.txt").unwrap();
        assert_eq!(arg, r#"/select,"C:\Users\My Name\file, v1.txt""#);
        assert!(build_explorer_select_arg("C:\\Bad\"Inject").is_err());
    }

    #[test]
    fn test_cleaner_source_contains_no_direct_fs_remove_calls() {
        let banned_a = ["remove", "_file"].concat();
        let banned_b = ["remove", "_dir_all"].concat();
        for src in [
            include_str!("guard.rs"),
            include_str!("precheck.rs"),
            include_str!("recycle.rs"),
            include_str!("mod.rs"),
        ] {
            let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
            assert!(!prod.contains(&banned_a), "forbidden call detected: {banned_a}");
            assert!(!prod.contains(&banned_b), "forbidden call detected: {banned_b}");
        }
    }
}
