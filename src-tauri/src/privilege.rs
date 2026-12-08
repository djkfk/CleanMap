use std::mem::size_of;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, ERROR_SUCCESS, HANDLE, LUID,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, TokenElevation,
    LUID_AND_ATTRIBUTES, SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{SHQueryRecycleBinW, ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHQUERYRBINFO};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::models::DriveBrief;

const DRIVE_FIXED_TYPE: u32 = 3;

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn should_auto_elevate(args: &[String], elevated: bool) -> bool {
    if elevated {
        return false;
    }
    !args
        .iter()
        .any(|a| a == "--degraded" || a == "--no-elevate")
}

pub fn try_relaunch_elevated() -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
    let exe_w = to_wide_null(&exe.to_string_lossy());
    unsafe {
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe_w.as_ptr()),
            lpParameters: PCWSTR::null(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        match ShellExecuteExW(&mut sei) {
            Ok(()) => Ok(true),
            Err(err) => {
                if GetLastError() == ERROR_CANCELLED {
                    Ok(false)
                } else {
                    Err(format!("请求管理员权限失败: {err}"))
                }
            }
        }
    }
}

pub fn enable_backup_privilege() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut luid).is_err() {
            let _ = CloseHandle(token);
            return false;
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let adjusted = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None).is_ok();
        let last_err = GetLastError();
        let _ = CloseHandle(token);
        adjusted && last_err == ERROR_SUCCESS
    }
}

fn query_volume_label(root_w: &[u16]) -> String {
    let mut name_buf = [0u16; 260];
    unsafe {
        if GetVolumeInformationW(
            PCWSTR(root_w.as_ptr()),
            Some(&mut name_buf),
            None,
            None,
            None,
            None,
        )
        .is_ok()
        {
            let len = name_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if len > 0 {
                return String::from_utf16_lossy(&name_buf[..len]);
            }
        }
    }
    String::new()
}

pub fn query_recycle_bin_bytes(root_path: &str) -> u64 {
    let root_w = to_wide_null(root_path);
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    unsafe {
        if SHQueryRecycleBinW(PCWSTR(root_w.as_ptr()), &mut info).is_ok() {
            info.i64Size.max(0) as u64
        } else {
            0
        }
    }
}

pub fn list_fixed_drives_with_recycle() -> Vec<DriveBrief> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    if len == 0 {
        return Vec::new();
    }

    let mut drives = Vec::new();
    let slice = &buf[..len.min(buf.len())];
    for part in slice.split(|&c| c == 0) {
        if part.is_empty() {
            continue;
        }
        let root_path = String::from_utf16_lossy(part);
        let root_w = to_wide_null(&root_path);
        let drive_type = unsafe { GetDriveTypeW(PCWSTR(root_w.as_ptr())) };
        if drive_type != DRIVE_FIXED_TYPE {
            continue;
        }

        let mut total_bytes = 0u64;
        let mut free_bytes = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(root_w.as_ptr()),
                None,
                Some(&mut total_bytes),
                Some(&mut free_bytes),
            )
            .is_ok()
        };
        if !ok || total_bytes == 0 {
            continue;
        }

        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let recycle_bin_bytes = query_recycle_bin_bytes(&root_path).min(used_bytes);
        let vol_name = query_volume_label(&root_w);
        let label = if vol_name.is_empty() {
            root_path.clone()
        } else {
            format!("{root_path} ({vol_name})")
        };

        drives.push(DriveBrief {
            root_path,
            label,
            total_bytes,
            used_bytes,
            recycle_bin_bytes,
            free_bytes,
        });
    }
    drives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_auto_elevate_respects_degraded_flag() {
        assert!(should_auto_elevate(&[], false));
        assert!(!should_auto_elevate(&["--degraded".into()], false));
        assert!(!should_auto_elevate(&[], true));
    }

    #[test]
    fn test_list_fixed_drives_includes_c_drive_with_consistent_math() {
        let drives = list_fixed_drives_with_recycle();
        let c = drives
            .iter()
            .find(|d| d.root_path.eq_ignore_ascii_case("C:\\"))
            .expect("C drive must exist");
        assert!(c.total_bytes > 0);
        assert_eq!(c.used_bytes + c.free_bytes, c.total_bytes);
        assert!(c.recycle_bin_bytes <= c.used_bytes);
    }
}
