use std::fs;
use std::path::{Path, PathBuf};

use directories::BaseDirs;

use crate::error::{DbError, DbResult};

pub const APP_BUNDLE_ID: &str = "com.folio.workstation";

/// 客户端运行态本地存储路径（严格遵循 PLAN.md §3.1 规避网盘实时同步损坏风险）
/// - macOS: `~/Library/Application Support/com.folio.workstation/`
/// - Windows: `%APPDATA%\com.folio.workstation\`
#[derive(Debug, Clone)]
pub struct FolioPaths {
    pub root_dir: PathBuf,
    pub db_path: PathBuf,
    pub attachments_dir: PathBuf,
    pub backups_dir: PathBuf,
    pub cloud_sync_warning: Option<&'static str>,
}

impl FolioPaths {
    pub fn resolve(override_dir: Option<PathBuf>) -> DbResult<Self> {
        let root_dir = if let Some(dir) = override_dir {
            dir
        } else if let Ok(env_dir) = std::env::var("FOLIO_DATA_DIR") {
            let trimmed = env_dir.trim();
            if !trimmed.is_empty() {
                PathBuf::from(trimmed)
            } else {
                Self::default_platform_dir()?
            }
        } else {
            Self::default_platform_dir()?
        };

        let attachments_dir = root_dir.join("attachments");
        let backups_dir = root_dir.join("backups");
        fs::create_dir_all(&root_dir)?;
        fs::create_dir_all(&attachments_dir)?;
        fs::create_dir_all(&backups_dir)?;

        let db_path = root_dir.join("folio.db");
        let cloud_sync_warning = detect_cloud_synced_path(&root_dir);

        Ok(Self {
            root_dir,
            db_path,
            attachments_dir,
            backups_dir,
            cloud_sync_warning,
        })
    }

    pub fn default_platform_dir() -> DbResult<PathBuf> {
        let base = BaseDirs::new().ok_or_else(|| {
            DbError::Validation("无法解析当前操作系统的标准用户数据目录 (AppData)".to_string())
        })?;
        Ok(base.data_dir().join(APP_BUNDLE_ID))
    }
}

/// 检测路径是否位于实时同步网盘目录内（Seafile / iCloud / OneDrive / Dropbox）
pub fn detect_cloud_synced_path(path: &Path) -> Option<&'static str> {
    let lower = path.to_string_lossy().to_lowercase();
    if lower.contains("seafile") {
        Some("检测到数据库目录位于 Seafile 同步盘内，建议改用系统标准 AppData 目录以避免 WAL 锁冲突")
    } else if lower.contains("mobile documents") || lower.contains("icloud") {
        Some("检测到数据库目录位于 iCloud 同步目录内，建议改用系统标准 AppData 目录以避免 SQLite 损坏")
    } else if lower.contains("onedrive") {
        Some("检测到数据库目录位于 OneDrive 同步目录内，建议改用系统标准 AppData 目录以避免 SQLite 损坏")
    } else if lower.contains("dropbox") {
        Some("检测到数据库目录位于 Dropbox 同步目录内，建议改用系统标准 AppData 目录以避免 SQLite 损坏")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cloud_sync_risk_directories() {
        assert!(detect_cloud_synced_path(Path::new("/Users/scholar/OneDrive/workstation")).is_some());
        assert!(detect_cloud_synced_path(Path::new(
            "/Users/scholar/Library/Application Support/com.folio.workstation"
        ))
        .is_none());
    }
}
