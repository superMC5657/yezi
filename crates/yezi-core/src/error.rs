use serde::{Serialize, Serializer};
use thiserror::Error;

/// 结构化应用错误分类，供 GPUI 识别门禁（如 [`AppErrorKind::UnverifiedChecksum`]）与差异化提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppErrorKind {
    UnverifiedChecksum,
    InvalidInput,
    NotFound,
    Database,
    Io,
    Json,
    Http,
    Other,
}

/// 应用统一错误类型（实现 `thiserror` + `Serialize` + `From` 转换链）。
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    Message(String),

    #[error("unverified-asset-required: 该资产未提供官方 SHA-256 校验清单，无法验证文件完整性，已默认拒绝安装。可在确认弹窗了解风险后显式继续，或改用带 checksums 清单的版本 ({asset_name})")]
    UnverifiedChecksum { app_id: String, asset_name: String },

    #[error("{0}")]
    InvalidInput(String),

    #[error("{0}")]
    NotFound(String),

    #[error(transparent)]
    Database(#[from] rusqlite::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Http(#[from] reqwest::Error),
}

impl AppError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self::Message(msg.into())
    }

    pub fn unverified_checksum(app_id: impl Into<String>, asset_name: impl Into<String>) -> Self {
        Self::UnverifiedChecksum {
            app_id: app_id.into(),
            asset_name: asset_name.into(),
        }
    }

    pub fn invalid_input(msg: impl Into<String>) -> Self {
        Self::InvalidInput(msg.into())
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }

    pub fn kind(&self) -> AppErrorKind {
        match self {
            Self::UnverifiedChecksum { .. } => AppErrorKind::UnverifiedChecksum,
            Self::InvalidInput(_) => AppErrorKind::InvalidInput,
            Self::NotFound(_) => AppErrorKind::NotFound,
            Self::Database(_) => AppErrorKind::Database,
            Self::Io(_) => AppErrorKind::Io,
            Self::Json(_) => AppErrorKind::Json,
            Self::Http(_) => AppErrorKind::Http,
            Self::Message(_) => AppErrorKind::Other,
        }
    }

    pub fn is_unverified_checksum(&self) -> bool {
        matches!(self, Self::UnverifiedChecksum { .. })
    }
}

impl From<String> for AppError {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}

impl From<&str> for AppError {
    fn from(s: &str) -> Self {
        Self::Message(s.to_string())
    }
}

impl From<AppError> for String {
    fn from(e: AppError) -> Self {
        e.to_string()
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
