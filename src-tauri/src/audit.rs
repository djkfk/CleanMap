use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use crate::models::AuditRecord;

pub const MAX_AUDIT_LOG_BYTES: u64 = 5 * 1024 * 1024;
const AUDIT_FILE_NAME: &str = "cleanup_history.jsonl";
const AUDIT_BACKUP_NAME: &str = "cleanup_history.jsonl.1";

pub fn default_audit_log_dir() -> PathBuf {
    let local_app = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    local_app.join("ClearMap").join("logs")
}

pub fn append_audit_record(log_dir: &Path, record: &AuditRecord) -> Result<(), std::io::Error> {
    fs::create_dir_all(log_dir)?;
    let main_path = log_dir.join(AUDIT_FILE_NAME);
    let backup_path = log_dir.join(AUDIT_BACKUP_NAME);

    let line = serde_json::to_string(record)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let incoming_len = (line.len() + 1) as u64;

    if let Ok(meta) = fs::metadata(&main_path) {
        if meta.len().saturating_add(incoming_len) > MAX_AUDIT_LOG_BYTES {
            if backup_path.exists() {
                let _ = fs::remove_file(&backup_path);
            }
            fs::rename(&main_path, &backup_path)?;
        }
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&main_path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

pub fn read_audit_records(log_dir: &Path, limit: usize) -> Vec<AuditRecord> {
    let mut records = Vec::new();
    for file_name in [AUDIT_FILE_NAME, AUDIT_BACKUP_NAME] {
        let p = log_dir.join(file_name);
        let Ok(f) = File::open(&p) else {
            continue;
        };
        let reader = BufReader::new(f);
        let mut local: Vec<AuditRecord> = reader
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<AuditRecord>(&line).ok())
            .collect();
        local.reverse();
        records.extend(local);
        if records.len() >= limit {
            break;
        }
    }
    records.truncate(limit);
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuditRecord;

    #[test]
    fn test_audit_log_rotates_at_5mb_cap() {
        let log_dir =
            std::env::temp_dir().join(format!("clearmap_audit_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&log_dir);
        std::fs::create_dir_all(&log_dir).unwrap();

        let big_path = "C:\\Users\\Test\\AppData\\Local\\Temp\\".to_string() + &"x".repeat(4096);
        let rec = AuditRecord {
            timestamp_utc: 1700000000,
            freed_bytes: 1024,
            skipped_locked_bytes: 0,
            skipped_denied_bytes: 0,
            paths: vec![big_path],
        };

        for i in 0..1350 {
            let mut r = rec.clone();
            r.timestamp_utc += i;
            append_audit_record(&log_dir, &r).unwrap();
        }

        let main_log = log_dir.join("cleanup_history.jsonl");
        let backup_log = log_dir.join("cleanup_history.jsonl.1");
        assert!(main_log.exists());
        assert!(backup_log.exists());
        assert!(std::fs::metadata(&main_log).unwrap().len() < 5 * 1024 * 1024);

        let recent = read_audit_records(&log_dir, 5);
        assert_eq!(recent.len(), 5);
        assert!(recent[0].timestamp_utc > recent[4].timestamp_utc);

        let _ = std::fs::remove_dir_all(&log_dir);
    }
}
