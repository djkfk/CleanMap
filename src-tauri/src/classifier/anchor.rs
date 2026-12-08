use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
    REG_EXPAND_SZ,
};

use crate::privilege::to_wide_null;

#[derive(Clone, Debug)]
pub struct AnchorMap {
    anchors: HashMap<String, String>,
    pub user_profile_raw: String,
    pub user_name: String,
}

pub fn normalize_win_path(p: &str) -> String {
    let mut s = p.trim().replace('/', "\\");
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    }
    s.to_ascii_lowercase()
}

fn expand_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "SystemRoot",
        "SystemDrive",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ] {
        if let Ok(val) = std::env::var(var) {
            let pat = format!("%{var}%");
            if let Some(pos) = out.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
                let mut replaced = String::with_capacity(out.len() + val.len());
                replaced.push_str(&out[..pos]);
                replaced.push_str(&val);
                replaced.push_str(&out[pos + pat.len()..]);
                out = replaced;
            }
        }
    }
    out
}

fn read_hkcu_shell_folder(value_name: &str) -> Option<String> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let name_w = to_wide_null(value_name);
        let mut buf = [0u16; 520];
        let mut buf_bytes = (buf.len() * 2) as u32;
        let mut reg_type = 0u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut reg_type as *mut u32 as *mut _),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut buf_bytes),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok || (reg_type != REG_SZ.0 && reg_type != REG_EXPAND_SZ.0) {
            return None;
        }
        let u16_len = (buf_bytes as usize) / 2;
        let slice = &buf[..u16_len.min(buf.len())];
        let trimmed_len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let raw = String::from_utf16_lossy(&slice[..trimmed_len]);
        let expanded = expand_env_vars(&raw);
        if expanded.is_empty() {
            None
        } else {
            Some(expanded)
        }
    }
}

impl AnchorMap {
    pub fn resolve_system_anchors() -> Self {
        let mut anchors = HashMap::new();
        let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| format!("{sys_drive}\\Windows"));
        let pf = std::env::var("ProgramFiles")
            .unwrap_or_else(|_| format!("{sys_drive}\\Program Files"));
        let pf86 = std::env::var("ProgramFiles(x86)")
            .unwrap_or_else(|_| format!("{sys_drive}\\Program Files (x86)"));
        let prog_data = std::env::var("ProgramData")
            .unwrap_or_else(|_| format!("{sys_drive}\\ProgramData"));
        let user_profile = std::env::var("USERPROFILE")
            .unwrap_or_else(|_| format!("{sys_drive}\\Users\\Default"));
        let local_app = std::env::var("LOCALAPPDATA")
            .unwrap_or_else(|_| format!("{user_profile}\\AppData\\Local"));
        let roaming_app = std::env::var("APPDATA")
            .unwrap_or_else(|_| format!("{user_profile}\\AppData\\Roaming"));

        let desktop = read_hkcu_shell_folder("Desktop")
            .unwrap_or_else(|| format!("{user_profile}\\Desktop"));
        let documents = read_hkcu_shell_folder("Personal")
            .unwrap_or_else(|| format!("{user_profile}\\Documents"));
        let downloads = read_hkcu_shell_folder("{374DE290-123F-4565-9164-39C4925E467B}")
            .unwrap_or_else(|| format!("{user_profile}\\Downloads"));
        let pictures = read_hkcu_shell_folder("My Pictures")
            .unwrap_or_else(|| format!("{user_profile}\\Pictures"));

        let user_name = std::path::Path::new(&user_profile)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "User".to_string());

        anchors.insert("SYSTEM_DRIVE".to_string(), normalize_win_path(&sys_drive));
        anchors.insert("SYSTEM_ROOT".to_string(), normalize_win_path(&sys_root));
        anchors.insert("PROGRAM_FILES".to_string(), normalize_win_path(&pf));
        anchors.insert("PROGRAM_FILES_X86".to_string(), normalize_win_path(&pf86));
        anchors.insert("PROGRAM_DATA".to_string(), normalize_win_path(&prog_data));
        anchors.insert("USER_PROFILE".to_string(), normalize_win_path(&user_profile));
        anchors.insert("LOCAL_APPDATA".to_string(), normalize_win_path(&local_app));
        anchors.insert("APPDATA".to_string(), normalize_win_path(&roaming_app));
        anchors.insert("USER_DESKTOP".to_string(), normalize_win_path(&desktop));
        anchors.insert("USER_DOCUMENTS".to_string(), normalize_win_path(&documents));
        anchors.insert("USER_DOWNLOADS".to_string(), normalize_win_path(&downloads));
        anchors.insert("USER_PICTURES".to_string(), normalize_win_path(&pictures));

        Self {
            anchors,
            user_profile_raw: user_profile,
            user_name,
        }
    }

    pub fn for_test(drive: &str) -> Self {
        let d = drive.trim_end_matches(['\\', '/']);
        Self::for_profile_parts(d, &format!("{d}\\Users\\TestUser"), "TestUser")
    }

    pub fn for_path_for_test(user_profile_path: &str) -> Self {
        let p = user_profile_path.trim_end_matches(['\\', '/']);
        let drive = if p.len() >= 2 && p.as_bytes()[1] == b':' {
            &p[..2]
        } else {
            "C:"
        };
        let user_name = std::path::Path::new(p)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "User".to_string());
        Self::for_profile_parts(drive, p, &user_name)
    }

    fn for_profile_parts(d: &str, user_profile: &str, user_name: &str) -> Self {
        let mut anchors = HashMap::new();
        anchors.insert("SYSTEM_DRIVE".to_string(), normalize_win_path(d));
        anchors.insert("SYSTEM_ROOT".to_string(), normalize_win_path(&format!("{d}\\Windows")));
        anchors.insert("PROGRAM_FILES".to_string(), normalize_win_path(&format!("{d}\\Program Files")));
        anchors.insert("PROGRAM_FILES_X86".to_string(), normalize_win_path(&format!("{d}\\Program Files (x86)")));
        anchors.insert("PROGRAM_DATA".to_string(), normalize_win_path(&format!("{d}\\ProgramData")));
        anchors.insert("USER_PROFILE".to_string(), normalize_win_path(user_profile));
        anchors.insert("LOCAL_APPDATA".to_string(), normalize_win_path(&format!("{user_profile}\\AppData\\Local")));
        anchors.insert("APPDATA".to_string(), normalize_win_path(&format!("{user_profile}\\AppData\\Roaming")));
        anchors.insert("USER_DESKTOP".to_string(), normalize_win_path(&format!("{user_profile}\\Desktop")));
        anchors.insert("USER_DOCUMENTS".to_string(), normalize_win_path(&format!("{user_profile}\\Documents")));
        anchors.insert("USER_DOWNLOADS".to_string(), normalize_win_path(&format!("{user_profile}\\Downloads")));
        anchors.insert("USER_PICTURES".to_string(), normalize_win_path(&format!("{user_profile}\\Pictures")));
        Self {
            anchors,
            user_profile_raw: user_profile.to_string(),
            user_name: user_name.to_string(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.anchors.get(key).map(String::as_str)
    }
}
