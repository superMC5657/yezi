use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrendBoardId {
    Daily,
    Weekly,
    Monthly,
    New,
    Rising,
    Healthy,
}

impl TrendBoardId {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "daily" => Ok(Self::Daily),
            "weekly" => Ok(Self::Weekly),
            "monthly" => Ok(Self::Monthly),
            "new" => Ok(Self::New),
            "rising" => Ok(Self::Rising),
            "healthy" => Ok(Self::Healthy),
            other => Err(format!("trends: unknown board: {}", other)),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Weekly => "weekly",
            Self::Monthly => "monthly",
            Self::New => "new",
            Self::Rising => "rising",
            Self::Healthy => "healthy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrendBoardStatus {
    Ok,
    Empty,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrendErrorKind {
    Network,
    Timeout,
    RateLimited,
    Unavailable,
}

impl TrendErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::RateLimited => "rate-limited",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendFetchError {
    pub kind: TrendErrorKind,
    pub status: Option<u16>,
    pub retry_after_ms: Option<u64>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub via: Option<&'static str>,
    pub retried_429: bool,
    pub message: String,
}

impl TrendFetchError {
    pub fn new(kind: TrendErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            status: None,
            retry_after_ms: None,
            host: None,
            path: None,
            via: None,
            retried_429: false,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrendRepoItem {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub repo: String,
    pub stars: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars_gained: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forks: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrendBoardResponse {
    pub repos: Vec<TrendRepoItem>,
    pub status: TrendBoardStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<TrendErrorKind>,
    pub stale: bool,
}

impl TrendBoardResponse {
    pub fn ok(repos: Vec<TrendRepoItem>, stale: bool) -> Self {
        Self {
            repos,
            status: TrendBoardStatus::Ok,
            error_kind: None,
            stale,
        }
    }

    pub fn empty() -> Self {
        Self {
            repos: Vec::new(),
            status: TrendBoardStatus::Empty,
            error_kind: None,
            stale: false,
        }
    }

    pub fn error(kind: TrendErrorKind) -> Self {
        Self {
            repos: Vec::new(),
            status: TrendBoardStatus::Error,
            error_kind: Some(kind),
            stale: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct TrendRankIndexItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub stars: u64,
    #[serde(
        default,
        alias = "starsGained",
        skip_serializing_if = "Option::is_none"
    )]
    pub stars_gained: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forks: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TrendBoardIndexEnvelope {
    pub v: u8,
    pub items: Vec<TrendRankIndexItem>,
}
