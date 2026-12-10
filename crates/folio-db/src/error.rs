use folio_core::CoreError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite 数据库错误: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("领域模型错误: {0}")]
    Core(#[from] CoreError),

    #[error("JSON 序列化错误: {0}")]
    Json(#[from] serde_json::Error),

    #[error("文件系统错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("未找到记录: {0}")]
    NotFound(String),

    #[error("业务校验失败: {0}")]
    Validation(String),
}

pub type DbResult<T> = Result<T, DbError>;
