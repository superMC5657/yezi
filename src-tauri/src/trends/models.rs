use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    pub fn is_time_board(self) -> bool {
        matches!(self, Self::Daily | Self::Weekly | Self::Monthly)
    }

    pub fn is_doforce_board(self) -> bool {
        matches!(self, Self::Rising | Self::Healthy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    pub message: String,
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
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    pub stale: bool,
}

impl TrendBoardResponse {
    pub fn ok(repos: Vec<TrendRepoItem>, stale: bool) -> Self {
        Self {
            repos,
            status: "ok".to_string(),
            error_kind: None,
            stale,
        }
    }

    pub fn empty() -> Self {
        Self {
            repos: Vec::new(),
            status: "empty".to_string(),
            error_kind: None,
            stale: false,
        }
    }

    pub fn error(kind: TrendErrorKind) -> Self {
        Self {
            repos: Vec::new(),
            status: "error".to_string(),
            error_kind: Some(kind.as_str().to_string()),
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
