use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("校验失败: {0}")]
    Validation(String),

    #[error("解析失败: {0}")]
    Parse(String),

    #[error("JSON 序列化错误: {0}")]
    Serialization(#[from] serde_json::Error),
}

pub type CoreResult<T> = Result<T, CoreError>;
