//! 仓库批量查询：已登录时走 GraphQL，每 10 仓一组同时查询。
//!
//! - 仓库元数据连同最新正式版的安装包清单一起取回；GitHub GraphQL 不接受匿名请求，未登录时逐仓走
//!   REST `/repos/{owner}/{repo}`。拿不到结论的仓库回退旧载荷，不换通道重试。
//! - 已有元数据、只缺平台的列表只查最新正式版的安装包清单。

use super::graphql::{
    graphql_post_raw_with_timeout, rate_limited, repository_query, GqlError, GraphqlClient,
};
use super::http::BatchStop;
use super::search::{repo_payload_is_public, RepoCacheWrite, RepoEtagFetchOutcome};
use super::CatalogService;
use crate::models::AppSummary;
use crate::release_assets::{platforms_from_raw_assets, RawAsset, SizeGate};
use crate::trends::models::TrendErrorKind;
use futures_util::StreamExt;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::time::Duration;

/// 每个实例共用的列表请求并发上限。
pub const REPO_CONCURRENCY: usize = 5;

/// 每个 GraphQL 请求的仓库数。GitHub 的处理时间随仓库数增长，分组同时查询比整榜一次更快，
/// 单组失败也只影响本组。
const REPO_GRAPHQL_BATCH: usize = 10;

/// 一次平台回填中，所有失败组共用的逐仓探测预算。已知资产分页不完整的仓库单独补查。
const PLATFORM_FAILURE_PROBES: usize = 2;

pub(super) const REPO_FIELDS: &str = "\
    name description stargazerCount forkCount homepageUrl isPrivate visibility \
    defaultBranchRef { name } licenseInfo { key spdxId name } \
    repositoryTopics(first: 20) { nodes { topic { name } } }";

const RELEASE_FIELDS: &str = "\
    latestRelease { tagName releaseAssets(first: 100) { \
        pageInfo { hasNextPage } nodes { name size } } }";

/// 批量拉取中的一个仓库。
#[derive(Debug, Clone)]
pub struct RepoFetchRequest {
    pub owner: String,
    pub repo: String,
    pub pre_confirmed: Option<String>,
    pub cached_etag: Option<String>,
    pub cached_payload: Option<String>,
}

/// 单仓没有取得结果的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoFetchError {
    /// GitHub 明确答复没有这个仓库，不再展示旧卡。
    NotFound,
    Failed(TrendErrorKind),
}
type RepoFetchResult = Result<RepoEtagFetchOutcome, RepoFetchError>;

/// GraphQL 批量响应中单个仓库的结论。
enum RepoReply<T> {
    Found(T),
    NotFound,
    /// 没有结论：整组失败，或该仓库报错、缺失。
    Unavailable(TrendErrorKind),
}

#[derive(Deserialize)]
struct NameNode {
    name: String,
}

#[derive(Deserialize)]
struct TopicNode {
    topic: NameNode,
}

#[derive(Deserialize)]
struct TopicConnection {
    nodes: Vec<TopicNode>,
}

#[derive(Deserialize)]
struct AssetNode {
    name: String,
    size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssetConnection {
    page_info: PageInfo,
    nodes: Vec<AssetNode>,
}

/// 最新正式版的标签与安装包清单。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseNode {
    tag_name: String,
    release_assets: AssetConnection,
}

/// 缺字段或资产不全时平台未知；显式 null 才表示无发布。
#[derive(Deserialize)]
#[serde(untagged)]
enum LatestRelease {
    Published(ReleaseNode),
    Absent(()),
}

#[derive(Clone, Debug)]
pub(crate) struct LatestPlatforms {
    pub asset_names: Vec<String>,
    pub tag: Option<String>,
    pub platforms: Vec<String>,
}

enum ReleaseFacts {
    Complete(LatestPlatforms),
    Incomplete(Option<String>),
}

fn read_release(release: LatestRelease) -> ReleaseFacts {
    let LatestRelease::Published(release) = release else {
        return ReleaseFacts::Complete(LatestPlatforms {
            asset_names: Vec::new(),
            tag: None,
            platforms: Vec::new(),
        });
    };
    let tag = release.tag_name.trim();
    if tag.is_empty() {
        return ReleaseFacts::Incomplete(None);
    }
    let tag = Some(tag.to_owned());
    if release.release_assets.page_info.has_next_page {
        return ReleaseFacts::Incomplete(tag);
    }
    let assets: Vec<_> = release
        .release_assets
        .nodes
        .iter()
        .map(|asset| RawAsset {
            upstream_id: None,
            name: &asset.name,
            download_url: "",
            size_bytes: asset.size,
        })
        .collect();
    ReleaseFacts::Complete(LatestPlatforms {
        tag,
        platforms: platforms_from_raw_assets(&assets, SizeGate::Strict),
        asset_names: release
            .release_assets
            .nodes
            .into_iter()
            .map(|asset| asset.name)
            .collect(),
    })
}

/// 用最新正式版补齐平台与版本，返回是否确认没有可安装资产。
fn apply_latest_release(item: &mut AppSummary, release: LatestRelease) -> bool {
    let (tag, confirmed_other) = match read_release(release) {
        ReleaseFacts::Complete(latest) => {
            item.core.platforms = latest.platforms;
            (latest.tag, item.core.platforms.is_empty())
        }
        ReleaseFacts::Incomplete(tag) => (tag, false),
    };
    if let Some(tag) = tag {
        item.core.latest_version = tag;
    }
    confirmed_other
}

/// 只查最新正式版时的仓库节点。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoReleaseNode {
    is_private: Option<bool>,
    visibility: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    latest_release: LatestRelease,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RepoMetadata {
    pub(super) name: String,
    description: Option<String>,
    stargazer_count: u64,
    fork_count: u64,
    homepage_url: Option<String>,
    is_private: bool,
    visibility: String,
    default_branch_ref: Option<NameNode>,
    license_info: Option<yezi_model::catalog_models::GitHubLicense>,
    repository_topics: TopicConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoNode {
    #[serde(flatten)]
    metadata: RepoMetadata,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    latest_release: LatestRelease,
}

impl RepoNode {
    fn into_rest_payload(self) -> (String, LatestRelease) {
        (self.metadata.into_value().to_string(), self.latest_release)
    }
}

impl RepoMetadata {
    /// 转为 `/repos/{owner}/{repo}` 载荷的字段名与取值口径（`visibility` 小写、topics 按字母序）。
    pub(super) fn into_value(self) -> Value {
        let mut topics: Vec<String> = self
            .repository_topics
            .nodes
            .into_iter()
            .map(|node| node.topic.name)
            .collect();
        topics.sort_unstable();
        json!({
            "name": self.name,
            "description": self.description,
            "stargazers_count": self.stargazer_count,
            "forks_count": self.fork_count,
            "homepage": self.homepage_url,
            "private": self.is_private,
            "visibility": self.visibility.to_ascii_lowercase(),
            "default_branch": self.default_branch_ref.map(|branch| branch.name),
            "license": self.license_info,
            "topics": topics,
        })
    }
}

/// 逐别名读取结论。字段级错误会让节点缺值，因此只要错误路径落在该别名上就不采用其数据。
fn read_repo_replies<T: DeserializeOwned>(body: &Value, count: usize) -> Vec<RepoReply<T>> {
    let errors = body["errors"].as_array().map_or(&[][..], Vec::as_slice);
    let reason = if rate_limited(body) {
        TrendErrorKind::RateLimited
    } else {
        TrendErrorKind::Unavailable
    };
    (0..count)
        .map(|i| {
            let alias = format!("r{i}");
            let node = &body["data"][&alias];
            let own: Vec<&Value> = errors
                .iter()
                .filter(|error| error["path"][0].as_str() == Some(&alias))
                .collect();
            if own.is_empty() {
                if let Ok(repo) = T::deserialize(node) {
                    return RepoReply::Found(repo);
                }
            }
            if node.is_null() && own.iter().any(|error| error["type"] == "NOT_FOUND") {
                RepoReply::NotFound
            } else {
                RepoReply::Unavailable(reason)
            }
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Batch {
    Platforms,
    Trends,
}

impl Batch {
    fn ranges(self, len: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        const WAVE: usize = REPO_GRAPHQL_BATCH * REPO_CONCURRENCY;
        (0..len).step_by(WAVE).flat_map(move |start| {
            let n = (len - start).min(WAVE);
            let groups = n.div_ceil(REPO_GRAPHQL_BATCH);
            // 平台补查均分尾轮，保持总请求数和顺序。趋势榜沿用固定分组隔离失败范围。
            let boundary = move |i: usize| {
                start
                    + match self {
                        Self::Platforms => i * n / groups,
                        Self::Trends => (i * REPO_GRAPHQL_BATCH).min(n),
                    }
            };
            (0..groups).map(move |i| boundary(i)..boundary(i + 1))
        })
    }
}

/// 分组同时查询，每组一次请求、不重试；结果与入参逐位对齐。
async fn query_repos<T: DeserializeOwned>(
    slots: &tokio::sync::Semaphore,
    ctx: GraphqlClient<'_>,
    timeout: Duration,
    batch: Batch,
    fields: &str,
    repos: &[(&str, &str)],
) -> (Vec<RepoReply<T>>, Option<GqlError>) {
    let stop = std::sync::OnceLock::<GqlError>::new();
    let stopped = &stop;
    let auth = &crate::request_scope::CredentialKey::current(Some(ctx.token));
    let op = match batch {
        Batch::Platforms => "platforms-lite",
        Batch::Trends => "trend-enrich",
    };
    let groups = batch.ranges(repos.len()).map(|range| async move {
        let group = &repos[range];
        let unavailable = |kind| {
            (0..group.len())
                .map(|_| RepoReply::Unavailable(kind))
                .collect()
        };
        if let Some(error) = stopped.get() {
            return unavailable(error.kind());
        }
        let Ok(_permit) = slots.acquire().await else {
            return unavailable(TrendErrorKind::Unavailable);
        };
        // 等待共享并发槽期间，其他组可能已遇到限流，或用户已切换账号。
        if !auth.is_current() {
            let _ = stopped.set(GqlError::Unauthorized);
        }
        if let Some(error) = stopped.get() {
            return unavailable(error.kind());
        }
        let aliased = group
            .iter()
            .enumerate()
            .map(|(i, (owner, repo))| (i, *owner, *repo));
        let (query, variables) = repository_query(aliased, fields);
        match graphql_post_raw_with_timeout(ctx, &query, variables, op, timeout).await {
            Ok((body, can_continue)) => {
                if !can_continue || rate_limited(&body) {
                    let _ = stopped.set(GqlError::RateLimited);
                } else if let Some(error) = body["errors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|e| e["path"][0].is_null())
                    .find_map(super::graphql::permission_error)
                {
                    let _ = stopped.set(error);
                }
                read_repo_replies(&body, group.len())
            }
            Err(error) => {
                let kind = error.kind();
                if matches!(
                    error,
                    GqlError::Unauthorized | GqlError::RateLimited | GqlError::Forbidden(_)
                ) {
                    let _ = stopped.set(error);
                }
                unavailable(kind)
            }
        }
    });
    let replies = futures_util::stream::iter(groups)
        .buffered(REPO_CONCURRENCY)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .flatten()
        .collect();
    (replies, stop.into_inner())
}

#[derive(Clone, Copy)]
pub(crate) enum ProbeVisibility {
    Public,
    PrivateOrUnknown,
}

pub(crate) enum PlatformReply {
    Complete {
        latest: LatestPlatforms,
        public: bool,
    },
    Probe(ProbeVisibility),
    Failed(String),
}

/// 按输入顺序分配补查预算，确保并发完成顺序不会改变获准补查的仓库。
pub(crate) async fn fetch_latest_platforms(
    catalog: &CatalogService,
    token: &str,
    api_base: Option<&str>,
    repos: &[(&str, &str)],
    stop: &BatchStop,
) -> Vec<PlatformReply> {
    let ctx = GraphqlClient {
        client: &crate::shared_http_client(),
        api_base: api_base.unwrap_or(super::GITHUB_API_BASE),
        token,
    };
    let timeout = super::http::api_timeout();
    let fields = format!("isPrivate visibility {RELEASE_FIELDS}");
    let (replies, stopped) = query_repos::<RepoReleaseNode>(
        &catalog.context.repo_slots,
        ctx,
        timeout,
        Batch::Platforms,
        &fields,
        repos,
    )
    .await;
    let mut remaining = PLATFORM_FAILURE_PROBES;
    if stopped.is_some() {
        stop.stop();
    }
    let reason = stopped.map(GqlError::into_message);
    replies
        .into_iter()
        .map(|reply| {
            let incomplete = match reply {
                RepoReply::Found(node) => {
                    let public = node.is_private == Some(false)
                        && node.visibility.as_deref() == Some("PUBLIC");
                    if let ReleaseFacts::Complete(latest) = read_release(node.latest_release) {
                        return PlatformReply::Complete { latest, public };
                    }
                    Some(public)
                }
                RepoReply::NotFound | RepoReply::Unavailable(_) => None,
            };
            if let Some(message) = &reason {
                return PlatformReply::Failed(message.clone());
            }
            if let Some(public) = incomplete {
                return PlatformReply::Probe(if public {
                    ProbeVisibility::Public
                } else {
                    ProbeVisibility::PrivateOrUnknown
                });
            }
            if remaining == 0 {
                return PlatformReply::Failed("GitHub 批量查询失败，请稍后重试".into());
            }
            remaining -= 1;
            PlatformReply::Probe(ProbeVisibility::PrivateOrUnknown)
        })
        .collect()
}

impl CatalogService {
    /// 批量拉取仓库元数据（不探图标），结果与入参逐位对齐，单仓失败只影响自身。
    /// `timeout_each` 约束每一次 HTTP 请求（含 GraphQL 批量请求）；总数由调用方限制。
    /// `api_base` 仅测试指向本地 mock，生产传 `None`。
    pub async fn fetch_online_repos(
        &self,
        token: Option<&str>,
        timeout_each: Duration,
        requests: Vec<RepoFetchRequest>,
        api_base: Option<&str>,
    ) -> Vec<RepoFetchResult> {
        match token.filter(|token| !token.trim().is_empty()) {
            Some(token) => {
                self.fetch_repos_graphql(token, timeout_each, requests, api_base)
                    .await
            }
            None => {
                self.fetch_repos_rest(timeout_each, requests, api_base)
                    .await
            }
        }
    }

    async fn fetch_repos_rest(
        &self,
        timeout_each: Duration,
        requests: Vec<RepoFetchRequest>,
        api_base: Option<&str>,
    ) -> Vec<RepoFetchResult> {
        let stop = &BatchStop::new(
            &self.context,
            crate::request_scope::CredentialKey::current(None),
        );
        let fetch = |(idx, request): (usize, RepoFetchRequest)| async move {
            let Ok(_permit) = self.context.repo_slots.acquire().await else {
                return (
                    idx,
                    Err(RepoFetchError::Failed(TrendErrorKind::Unavailable)),
                );
            };
            if stop.stopped() {
                let stale = Self::stale_repo_outcome(
                    &crate::shared_http_client(),
                    &request.owner,
                    &request.repo,
                    request.cached_payload.as_deref(),
                    request.pre_confirmed,
                    false,
                    None,
                    // 匿名请求只会因限流中止本批。
                    TrendErrorKind::RateLimited,
                )
                .await;
                return (idx, stale.map_err(RepoFetchError::Failed));
            }
            let result = tokio::time::timeout(
                timeout_each,
                self.fetch_online_repo_with_etag_outcome_at(
                    &request.owner,
                    &request.repo,
                    None,
                    request.pre_confirmed,
                    request.cached_etag,
                    request.cached_payload,
                    false,
                    api_base,
                    Some(stop),
                ),
            )
            .await
            .unwrap_or(Err(TrendErrorKind::Timeout));
            (idx, result.map_err(RepoFetchError::Failed))
        };
        let mut done: Vec<_> =
            futures_util::stream::iter(requests.into_iter().enumerate().map(fetch))
                .buffer_unordered(REPO_CONCURRENCY)
                .collect()
                .await;
        done.sort_unstable_by_key(|(idx, _)| *idx);
        done.into_iter().map(|(_, result)| result).collect()
    }

    async fn fetch_repos_graphql(
        &self,
        token: &str,
        timeout_each: Duration,
        requests: Vec<RepoFetchRequest>,
        api_base: Option<&str>,
    ) -> Vec<RepoFetchResult> {
        let client = crate::shared_http_client();
        let ctx = GraphqlClient {
            client: &client,
            api_base: api_base.unwrap_or(super::GITHUB_API_BASE),
            token,
        };
        let repos: Vec<_> = requests
            .iter()
            .map(|request| (request.owner.as_str(), request.repo.as_str()))
            .collect();
        let fields = format!("{REPO_FIELDS} {RELEASE_FIELDS}");
        let (replies, _) = query_repos::<RepoNode>(
            &self.context.repo_slots,
            ctx,
            timeout_each,
            Batch::Trends,
            &fields,
            &repos,
        )
        .await;
        let mut results = Vec::with_capacity(requests.len());
        for (request, reply) in requests.into_iter().zip(replies) {
            let RepoFetchRequest {
                owner,
                repo,
                pre_confirmed,
                cached_payload,
                ..
            } = request;
            let outcome = match reply {
                RepoReply::NotFound => {
                    results.push(Err(RepoFetchError::NotFound));
                    continue;
                }
                RepoReply::Unavailable(kind) => {
                    Self::stale_repo_outcome(
                        &client,
                        &owner,
                        &repo,
                        cached_payload.as_deref(),
                        pre_confirmed,
                        false,
                        Some(token),
                        kind,
                    )
                    .await
                }
                RepoReply::Found(node) => {
                    let (payload, release) = node.into_rest_payload();
                    Self::build_summary_from_repo_json(
                        &client,
                        &owner,
                        &repo,
                        &payload,
                        pre_confirmed,
                        false,
                        Some(token),
                    )
                    .await
                    .map(|(mut item, raw_license)| {
                        let confirmed_other = apply_latest_release(&mut item, release);
                        RepoEtagFetchOutcome {
                            raw_license,
                            item,
                            is_explicitly_public: repo_payload_is_public(&payload),
                            cache_write: Some(RepoCacheWrite::Seed {
                                url: crate::github::github_repo_endpoint(&owner, &repo),
                                payload,
                                confirmed_other,
                            }),
                            touched_url: None,
                            is_stale: false,
                            failure: None,
                        }
                    })
                    .map_err(|_| TrendErrorKind::Unavailable)
                }
            };
            results.push(outcome.map_err(RepoFetchError::Failed));
        }
        results
    }
}

#[cfg(test)]
#[path = "repo_batch_tests.rs"]
mod tests;
