use serde::{Serialize, Serializer};
use std::sync::Arc;
use thiserror::Error;

/// 结构化应用错误分类，供 GPUI 识别门禁（如 [`AppErrorKind::UnverifiedChecksum`]）与差异化提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppErrorKind {
    UnverifiedChecksum,
    IntegrityMismatch,
    InstallNeedsVerification,
    RestartRequired,
    AlreadyCurrent,
    ReleaseChanged,
    DraftIdConflict,
    Cancelled,
    InvalidInput,
    PackageCommand,
    Database,
    Io,
    Json,
    Http,
    Other,
}

/// 应用统一错误类型（实现 `thiserror` + `Serialize` + `From` 转换链）。
#[derive(Debug, Clone, Error)]
pub enum AppError {
    #[error("{0}")]
    Message(String),

    #[error("unverified-asset-required: 该资产未提供官方 SHA-256 校验清单，无法验证文件完整性，已默认拒绝安装。可在确认弹窗了解风险后显式继续，或改用带 checksums 清单的版本 ({asset_name})")]
    UnverifiedChecksum { app_id: String, asset_name: String },

    /// A published digest exists and does not match the downloaded bytes.
    #[error("{0}")]
    IntegrityMismatch(String),

    #[error("draft-id-conflict: 已存在相同 ID：{0}")]
    DraftIdConflict(String),

    #[error("draft-already-cataloged: 应用目录里已有 {0}")]
    DraftAlreadyCataloged(String),

    /// 用户主动取消（下载被取消、安装/卸载向导被关闭或中止）；文案保持人类可读原样。
    #[error("{0}")]
    Cancelled(String),

    #[error("已取消安装授权")]
    AuthorizationCancelled,

    #[error("外部安装程序已退出，尚未核实目标程序的安装或更新效果；请重新检查已安装应用")]
    InstallNeedsVerification,

    #[error("系统安装器要求重启（{0}）；重启后请重新检查已安装应用")]
    RestartRequired(i32),

    #[error("本机已达到或超过目标版本，已跳过本次更新")]
    AlreadyCurrent,

    #[error("发布记录或安装包已变化，请刷新后重新确认")]
    ReleaseChanged,

    #[error("{0}")]
    InvalidInput(String),

    /// Status returned by the system package handoff. 127 is intentionally
    /// ambiguous: authorization denial and a missing executable both use it.
    #[error("{tool}{}: {diagnostic}", exit_code.map(|c| format!(" (exit {c})")).unwrap_or_default())]
    PackageCommand {
        tool: String,
        exit_code: Option<i32>,
        diagnostic: String,
    },

    /// A read-only handoff opportunity; no system change was requested or made.
    #[error("{message}")]
    DebRepairDetails { message: String, choice: String },

    #[error(transparent)]
    Database(Arc<rusqlite::Error>),

    #[error(transparent)]
    Io(Arc<std::io::Error>),

    #[error(transparent)]
    Json(Arc<serde_json::Error>),

    #[error("{0}")]
    Http(String),

    /// 远程读取失败，保留来源给出的原因。
    #[error("{0}")]
    Fetch(yezi_model::FetchFailure),
}

impl AppError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self::Message(msg.into())
    }

    pub fn http(msg: impl Into<String>) -> Self {
        Self::Http(msg.into())
    }

    pub fn unverified_checksum(app_id: impl Into<String>, asset_name: impl Into<String>) -> Self {
        Self::UnverifiedChecksum {
            app_id: app_id.into(),
            asset_name: asset_name.into(),
        }
    }

    pub fn cancelled(msg: impl Into<String>) -> Self {
        Self::Cancelled(msg.into())
    }

    pub fn invalid_input(msg: impl Into<String>) -> Self {
        Self::InvalidInput(msg.into())
    }

    pub fn kind(&self) -> AppErrorKind {
        match self {
            Self::UnverifiedChecksum { .. } => AppErrorKind::UnverifiedChecksum,
            Self::IntegrityMismatch(_) => AppErrorKind::IntegrityMismatch,
            Self::DraftIdConflict(_) | Self::DraftAlreadyCataloged(_) => {
                AppErrorKind::DraftIdConflict
            }
            Self::Cancelled(_) | Self::AuthorizationCancelled => AppErrorKind::Cancelled,
            Self::InstallNeedsVerification => AppErrorKind::InstallNeedsVerification,
            Self::RestartRequired(_) => AppErrorKind::RestartRequired,
            Self::AlreadyCurrent => AppErrorKind::AlreadyCurrent,
            Self::ReleaseChanged => AppErrorKind::ReleaseChanged,
            Self::InvalidInput(_) => AppErrorKind::InvalidInput,
            Self::PackageCommand { .. } | Self::DebRepairDetails { .. } => {
                AppErrorKind::PackageCommand
            }
            Self::Database(_) => AppErrorKind::Database,
            Self::Io(_) => AppErrorKind::Io,
            Self::Json(_) => AppErrorKind::Json,
            Self::Http(_) => AppErrorKind::Http,
            Self::Message(_) | Self::Fetch(_) => AppErrorKind::Other,
        }
    }

    /// 远程读取失败的原因。其他错误没有。
    pub fn fetch_kind(&self) -> Option<yezi_model::FetchErrorKind> {
        match self {
            Self::Fetch(failure) => Some(failure.kind),
            _ => None,
        }
    }

    pub fn is_unverified_checksum(&self) -> bool {
        matches!(self, Self::UnverifiedChecksum { .. })
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled(_) | Self::AuthorizationCancelled)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(Arc::new(error))
    }
}
impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(Arc::new(error))
    }
}
impl From<serde_json::Error> for AppError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(Arc::new(error))
    }
}

impl From<String> for AppError {
    fn from(s: String) -> Self {
        Self::Message(s)
    }
}

impl From<yezi_model::FetchFailure> for AppError {
    fn from(failure: yezi_model::FetchFailure) -> Self {
        Self::Fetch(failure)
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
