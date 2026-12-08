use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, GetFullPathNameW, FILE_ATTRIBUTE_REPARSE_POINT, INVALID_FILE_ATTRIBUTES,
};

use crate::classifier::anchor::{normalize_win_path, AnchorMap};
use crate::privilege::to_wide_null;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardError {
    ForbiddenPath(String),
    ReparsePointForbidden(String),
    NotFound(String),
    InvalidPath(String),
}

impl std::fmt::Display for GuardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GuardError::ForbiddenPath(p) => write!(f, "安全红线拦截：禁止清理系统或核心受保护路径 ({p})"),
            GuardError::ReparsePointForbidden(p) => {
                write!(f, "重解析点安全拦截：禁止清理软链接/目录联接 ({p})")
            }
            GuardError::NotFound(p) => write!(f, "目标路径已不存在: {p}"),
            GuardError::InvalidPath(p) => write!(f, "无效路径: {p}"),
        }
    }
}

pub fn resolve_full_path_win32(raw_path: &str) -> Result<String, GuardError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(GuardError::InvalidPath(raw_path.to_string()));
    }
    let normalized_slashes = trimmed.replace('/', "\\");
    if normalized_slashes.starts_with(r"\\.\")
        || normalized_slashes.to_ascii_lowercase().starts_with(r"\\?\unc\")
        || (normalized_slashes.starts_with(r"\\") && !normalized_slashes.starts_with(r"\\?\"))
    {
        return Err(GuardError::ForbiddenPath(raw_path.to_string()));
    }
    // 剥离 \\?\ 前缀后再交给 GetFullPathNameW，确保 .. 路径穿越被真实消解
    let without_ext = normalized_slashes
        .strip_prefix(r"\\?\")
        .unwrap_or(&normalized_slashes);
    let wide = to_wide_null(without_ext);
    let mut buf = [0u16; 1024];
    let len = unsafe { GetFullPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf), None) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(GuardError::InvalidPath(raw_path.to_string()));
    }
    let resolved = String::from_utf16_lossy(&buf[..len]);
    let rb = resolved.as_bytes();
    if rb.len() < 3 || !rb[0].is_ascii_alphabetic() || rb[1] != b':' || rb[2] != b'\\' {
        return Err(GuardError::ForbiddenPath(resolved));
    }
    Ok(resolved)
}

fn is_under_or_eq(path_norm: &str, base_norm: &str) -> bool {
    if path_norm == base_norm {
        return true;
    }
    if base_norm.ends_with('\\') {
        path_norm.starts_with(base_norm)
    } else {
        path_norm.starts_with(base_norm)
            && path_norm.as_bytes().get(base_norm.len()) == Some(&b'\\')
    }
}

pub fn assert_not_hardcoded_forbidden(
    raw_path: &str,
    anchors: &AnchorMap,
) -> Result<String, GuardError> {
    let resolved = resolve_full_path_win32(raw_path)?;
    let norm = normalize_win_path(&resolved);

    // 1. 驱动器根目录 (如 c:\)
    let bytes = norm.as_bytes();
    if norm.len() <= 3 && bytes.len() >= 2 && bytes[1] == b':' {
        return Err(GuardError::ForbiddenPath(resolved));
    }

    // 2. 分区根下系统核心文件/禁区目录 (对任意本地盘符生效，防止跨盘系统核心文件误删)
    if bytes.len() >= 3 && bytes[1] == b':' && bytes[2] == b'\\' {
        let after_drive = &norm[3..];
        let first_seg = after_drive.split('\\').next().unwrap_or("");
        if matches!(
            first_seg,
            "hiberfil.sys"
                | "pagefile.sys"
                | "swapfile.sys"
                | "bootmgr"
                | "bootnxt"
                | "ntldr"
                | "windows.old"
                | "system volume information"
                | "recovery"
                | "$recycle.bin"
                | "program files"
                | "program files (x86)"
        ) {
            return Err(GuardError::ForbiddenPath(resolved));
        }
        if after_drive.eq_ignore_ascii_case("users") {
            return Err(GuardError::ForbiddenPath(resolved));
        }
    }

    // 3. Windows 系统目录 (仅明确白名单 Temp 与 SoftwareDistribution\Download 放行)
    if let Some(win_root) = anchors.get("SYSTEM_ROOT") {
        if is_under_or_eq(&norm, win_root) {
            let allow_temp = format!("{win_root}\\temp");
            let allow_wu = format!("{win_root}\\softwaredistribution\\download");
            if !is_under_or_eq(&norm, &allow_temp) && !is_under_or_eq(&norm, &allow_wu) {
                return Err(GuardError::ForbiddenPath(resolved));
            }
        }
    }

    // 4. 锚定禁区本身: Program Files / Program Files (x86) 全子树
    for key in ["PROGRAM_FILES", "PROGRAM_FILES_X86"] {
        if let Some(base) = anchors.get(key) {
            if is_under_or_eq(&norm, base) {
                return Err(GuardError::ForbiddenPath(resolved));
            }
        }
    }

    // 5. 个人根容器与用户资料根自身（禁止整根端掉桌面/文档/下载/图片/AppData/UserProfile）
    for key in [
        "USER_PROFILE",
        "USER_DESKTOP",
        "USER_DOCUMENTS",
        "USER_DOWNLOADS",
        "USER_PICTURES",
        "LOCAL_APPDATA",
        "APPDATA",
        "PROGRAM_DATA",
    ] {
        if let Some(base) = anchors.get(key) {
            if norm == base {
                return Err(GuardError::ForbiddenPath(resolved));
            }
        }
    }

    Ok(resolved)
}

pub fn assert_not_reparse_point_live(path: &str) -> Result<(), GuardError> {
    let w = to_wide_null(path);
    let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Err(GuardError::NotFound(path.to_string()));
    }
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(GuardError::ReparsePointForbidden(path.to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::anchor::AnchorMap;

    #[test]
    fn test_hardcoded_guard_blocks_traversal_case_and_extended_prefixes() {
        let anchors = AnchorMap::for_test("C:");
        let forbidden = [
            r"C:\",
            r"C:\hiberfil.sys",
            r"c:\windows\system32",
            r"C:\Windows\Temp\..\..\Windows\WinSxS",
            r"\\?\C:\Program Files (x86)\",
            r"\\.\C:\Windows\System32",
            r"\\.\C:\Users\TestUser\AppData\Local\Temp",
            &format!(r"{}\Desktop", anchors.user_profile_raw),
            r"C:\Windows.old",
        ];
        for p in forbidden {
            assert!(
                assert_not_hardcoded_forbidden(p, &anchors).is_err(),
                "path should be blocked: {p}"
            );
        }

        assert!(assert_not_hardcoded_forbidden(r"C:\Windows\Temp\foo", &anchors).is_ok());
        assert!(assert_not_hardcoded_forbidden(
            &format!(r"{}\Downloads\old.iso", anchors.user_profile_raw),
            &anchors
        )
        .is_ok());
    }
}
