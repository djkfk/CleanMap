pub mod win32;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::models::ScanProgressPayload;
use crate::store::TreeStore;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanError {
    Cancelled,
    InvalidPath(String),
    Io(String),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScanError::Cancelled => write!(f, "扫描已由用户中止"),
            ScanError::InvalidPath(p) => write!(f, "无效的扫描路径: {p}"),
            ScanError::Io(e) => write!(f, "扫描 IO 错误: {e}"),
        }
    }
}

pub trait DiskScanner: Send + Sync {
    fn scan(
        &self,
        root_path: &str,
        cancel: Arc<AtomicBool>,
        on_progress: Box<dyn Fn(ScanProgressPayload) + Send + Sync>,
    ) -> Result<TreeStore, ScanError>;
}
