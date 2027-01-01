use serde::{Deserialize, Serialize};
use yezi_model::FetchErrorKind;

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

    /// 榜单增量覆盖的周期。rising 与 healthy 的上游只给出当日增量（ADR-0011）。
    pub fn growth_period(self) -> GrowthPeriod {
        match self {
            Self::Daily | Self::Rising | Self::Healthy => GrowthPeriod::Today,
            Self::Weekly | Self::New => GrowthPeriod::Week,
            Self::Monthly => GrowthPeriod::Month,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrowthPeriod {
    Today,
    Week,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrendBoardStatus {
    Ok,
    Empty,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrendFetchError {
    pub kind: FetchErrorKind,
    pub status: Option<u16>,
    pub retry_after_ms: Option<u64>,
    pub host: Option<String>,
    pub path: Option<String>,
    pub via: Option<&'static str>,
    pub retried_429: bool,
    pub message: String,
}

impl TrendFetchError {
    pub fn new(kind: FetchErrorKind, message: impl Into<String>) -> Self {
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
    /// 上游给出的主要语言，供不支持语言参数的榜单本地筛选。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrendBoardResponse {
    pub repos: Vec<TrendRepoItem>,
    /// 各行增量覆盖的周期。
    pub growth_period: GrowthPeriod,
    pub status: TrendBoardStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<FetchErrorKind>,
    pub stale: bool,
    /// 榜单名次的取得时间（Unix 秒）。没有可信时间时省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_at: Option<i64>,
}

impl TrendBoardResponse {
    pub fn ok(board: TrendBoardId, repos: Vec<TrendRepoItem>, stale: bool) -> Self {
        Self {
            repos,
            growth_period: board.growth_period(),
            status: TrendBoardStatus::Ok,
            error_kind: None,
            stale,
            cached_at: None,
        }
    }

    /// 空榜与旧榜都保留取得时间，旧榜另外交代失败原因。
    pub(crate) fn from_rows(board: TrendBoardId, rows: BoardRows) -> Self {
        let stale = rows.stale.is_some();
        let status = if rows.repos.is_empty() && !stale {
            TrendBoardStatus::Empty
        } else {
            TrendBoardStatus::Ok
        };
        Self {
            status,
            error_kind: rows.stale,
            cached_at: rows.cached_at,
            ..Self::ok(board, rows.repos, stale)
        }
    }

    pub fn error(board: TrendBoardId, kind: FetchErrorKind) -> Self {
        Self {
            status: TrendBoardStatus::Error,
            error_kind: Some(kind),
            ..Self::ok(board, Vec::new(), false)
        }
    }
}

/// 一次榜单读取的名次与来历。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BoardRows {
    pub repos: Vec<TrendRepoItem>,
    /// 回退旧榜时本次请求的失败原因。
    pub stale: Option<FetchErrorKind>,
    pub cached_at: Option<i64>,
    /// 缓存写入时还没有记录语言，不能据此按语言筛选。
    pub languages_missing: bool,
}

impl BoardRows {
    /// 刚从上游取得的名次。
    pub(crate) fn fetched(repos: Vec<TrendRepoItem>) -> Self {
        Self {
            repos,
            cached_at: Some(crate::now_secs()),
            ..Default::default()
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TrendBoardIndexEnvelope {
    pub v: u8,
    /// 写入时已记录上游给出的语言，没有语言的行确实没有。
    #[serde(default)]
    pub languages: bool,
    pub items: Vec<TrendRankIndexItem>,
}
