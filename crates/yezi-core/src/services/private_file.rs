//! 安装和导出共用的私有文件约定：任务编号、存储错误、下载前的摘要依据和传输失败的归类。
//! 各自的任务表、目录和命令互不相通。
use crate::models::AssetChecksum;
use std::io;
use yezi_net::transfer::PrivateError;

pub(super) const STORAGE: &str = "storage_failed";
pub(super) const DIGEST_UNAVAILABLE: &str = "digest_unavailable";

/// 编号同时是私有目录名，只接受 32 位小写十六进制。
pub(super) fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

pub(super) fn storage_error(e: io::Error) -> &'static str {
    if e.kind() == io::ErrorKind::StorageFull {
        "no_space"
    } else {
        STORAGE
    }
}

/// 取得文件失败的原因。与摘要有关的几种还会改变任务记录的摘要结论。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fault {
    Conflict,
    Unavailable,
    /// 实际得到的 SHA-256。
    Mismatch(String),
    Other(&'static str),
}

impl Fault {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Conflict => "digest_conflict",
            Self::Unavailable => DIGEST_UNAVAILABLE,
            Self::Mismatch(_) => "digest_mismatch",
            Self::Other(reason) => reason,
        }
    }
}

impl From<PrivateError> for Fault {
    fn from(err: PrivateError) -> Self {
        match err {
            PrivateError::Network => Self::Other("network_failed"),
            PrivateError::Storage(e) => Self::Other(storage_error(e)),
            PrivateError::Cancelled => Self::Other("cancelled"),
            PrivateError::InvalidDigest => Self::Unavailable,
            PrivateError::Mismatch { actual, .. } => Self::Mismatch(actual),
        }
    }
}

/// 只有依据明确时才开始下载：有摘要，或确认发布方没有提供。
pub(super) fn check_basis(
    checksum: AssetChecksum,
    sha256: Option<&str>,
) -> std::result::Result<(), Fault> {
    match (checksum, sha256) {
        (AssetChecksum::Available, Some(_)) | (AssetChecksum::Absent, None) => Ok(()),
        (AssetChecksum::Conflict, _) => Err(Fault::Conflict),
        _ => Err(Fault::Unavailable),
    }
}
