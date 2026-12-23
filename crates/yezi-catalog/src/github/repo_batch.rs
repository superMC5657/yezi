//! 仓库元数据批量拉取：已登录时把没有 ETag 的仓库合并为一次 GraphQL 请求；
//! 匿名请求、带 ETag 的条件请求与 GraphQL 未能给出结论的仓库走 REST `/repos/{owner}/{repo}`。

use super::graphql::{
    graphql_post_raw_with_timeout, rate_limited, repository_query, GqlError, GraphqlClient,
};
use super::http::BatchStop;
use super::search::{repo_payload_is_public, RepoCacheWrite, RepoEtagFetchOutcome};
use super::CatalogService;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// REST 单仓请求并发上限。
const REPO_REST_CONCURRENCY: usize = 5;

const REPO_FIELDS: &str = "\
    name description stargazerCount forkCount homepageUrl isPrivate visibility \
    defaultBranchRef { name } licenseInfo { key spdxId } \
    repositoryTopics(first: 20) { nodes { topic { name } } }";

/// 批量拉取中的一个仓库。
#[derive(Debug, Clone)]
pub struct RepoFetchRequest {
    pub owner: String,
    pub repo: String,
    pub pre_confirmed: Option<String>,
    pub cached_etag: Option<String>,
    pub cached_payload: Option<String>,
}

impl RepoFetchRequest {
    fn has_etag(&self) -> bool {
        self.cached_etag
            .as_deref()
            .is_some_and(|etag| !etag.trim().is_empty())
    }
}

#[derive(Debug)]
pub enum RepoFetchError {
    NotFound,
    Unavailable,
}
type RepoFetchResult = Result<RepoEtagFetchOutcome, RepoFetchError>;

/// GraphQL 批量响应中单个别名的结论。
#[derive(Debug, PartialEq)]
enum RepoReply {
    /// 与 REST 同形的仓库 JSON。
    Found(String),
    NotFound,
    /// 凭据失效或已限流。
    Unavailable,
    /// GraphQL 没有给出结论，改走 REST。
    Unresolved,
}

#[derive(Deserialize)]
struct NameNode {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LicenseNode {
    key: Option<String>,
    spdx_id: Option<String>,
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
#[serde(rename_all = "camelCase")]
struct RepoNode {
    name: String,
    description: Option<String>,
    stargazer_count: u64,
    fork_count: u64,
    homepage_url: Option<String>,
    is_private: bool,
    visibility: String,
    default_branch_ref: Option<NameNode>,
    license_info: Option<LicenseNode>,
    repository_topics: TopicConnection,
}

impl RepoNode {
    /// 转为 `/repos/{owner}/{repo}` 载荷的字段名与取值口径（`visibility` 小写、topics 按字母序）。
    fn into_rest_payload(self) -> String {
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
            "license": self
                .license_info
                .map(|license| json!({ "key": license.key, "spdx_id": license.spdx_id })),
            "topics": topics,
        })
        .to_string()
    }
}

/// 逐别名读取结论。字段级错误会让节点缺值，因此只要错误路径落在该别名上就不采用其数据。
fn read_repo_replies(body: &Value, count: usize) -> Vec<RepoReply> {
    let errors = body["errors"].as_array().map_or(&[][..], Vec::as_slice);
    let limited = rate_limited(body);
    (0..count)
        .map(|i| {
            let alias = format!("r{i}");
            let node = &body["data"][&alias];
            let own: Vec<&Value> = errors
                .iter()
                .filter(|error| error["path"][0].as_str() == Some(&alias))
                .collect();
            if own.is_empty() {
                if let Ok(repo) = RepoNode::deserialize(node) {
                    return RepoReply::Found(repo.into_rest_payload());
                }
            }
            let missing = node.is_null() && own.iter().any(|error| error["type"] == "NOT_FOUND");
            if missing {
                RepoReply::NotFound
            } else if limited {
                RepoReply::Unavailable
            } else {
                RepoReply::Unresolved
            }
        })
        .collect()
}

/// 单次 GraphQL 批量查询，结论与 `requests` 逐位对齐；不重试。
async fn query_repo_batch(
    client: &reqwest::Client,
    api_base: Option<&str>,
    token: &str,
    budget: Duration,
    requests: &[(usize, RepoFetchRequest)],
    stop: &BatchStop,
) -> Vec<RepoReply> {
    let ctx = GraphqlClient {
        client,
        api_base: api_base.unwrap_or(super::GITHUB_API_BASE),
        token,
    };
    let repos = requests
        .iter()
        .enumerate()
        .map(|(i, (_, request))| (i, request.owner.as_str(), request.repo.as_str()));
    let (query, variables) = repository_query(repos, REPO_FIELDS);
    match graphql_post_raw_with_timeout(ctx, &query, variables, "trend-enrich", budget).await {
        Ok((body, _)) => {
            if rate_limited(&body) {
                stop.stop();
            }
            read_repo_replies(&body, requests.len())
        }
        Err(GqlError::Unauthorized | GqlError::RateLimited) => {
            stop.stop();
            requests.iter().map(|_| RepoReply::Unavailable).collect()
        }
        Err(_) => requests.iter().map(|_| RepoReply::Unresolved).collect(),
    }
}

impl CatalogService {
    /// 批量拉取仓库元数据（不探图标），结果与入参逐位对齐，单仓失败只影响自身。
    /// `timeout_each` 约束每一次 HTTP 请求（含 GraphQL 批量请求）；单批数量由调用方限制。
    /// `api_base` 仅测试指向本地 mock，生产传 `None`。
    pub async fn fetch_online_repos(
        &self,
        token: Option<&str>,
        timeout_each: Duration,
        requests: Vec<RepoFetchRequest>,
        api_base: Option<&str>,
    ) -> Vec<RepoFetchResult> {
        let batch_token = token.filter(|t| !t.trim().is_empty());
        let (batch, conditional): (Vec<_>, Vec<_>) = requests
            .into_iter()
            .enumerate()
            .partition(|(_, request)| batch_token.is_some() && !request.has_etag());
        let stop = BatchStop::default();
        let ((mut done, unresolved), conditional) = tokio::join!(
            self.fetch_repos_graphql(batch_token, timeout_each, batch, api_base, &stop),
            self.fetch_repos_rest(token, timeout_each, conditional, api_base, &stop),
        );
        done.extend(conditional);
        done.extend(
            self.fetch_repos_rest(token, timeout_each, unresolved, api_base, &stop)
                .await,
        );
        done.sort_unstable_by_key(|(idx, _)| *idx);
        done.into_iter().map(|(_, result)| result).collect()
    }

    async fn fetch_repos_rest(
        &self,
        token: Option<&str>,
        timeout_each: Duration,
        requests: Vec<(usize, RepoFetchRequest)>,
        api_base: Option<&str>,
        stop: &BatchStop,
    ) -> Vec<(usize, RepoFetchResult)> {
        futures_util::stream::iter(requests.into_iter().map(|(idx, request)| async move {
            if stop.stopped() {
                let stale = Self::stale_repo_outcome(
                    &crate::shared_http_client(),
                    &request.owner,
                    &request.repo,
                    request.cached_payload.as_deref(),
                    request.pre_confirmed,
                    false,
                    token,
                )
                .await;
                return (idx, stale.map_err(|_| RepoFetchError::Unavailable));
            }
            let result = tokio::time::timeout(
                timeout_each,
                self.fetch_online_repo_with_etag_outcome_at(
                    &request.owner,
                    &request.repo,
                    token,
                    request.pre_confirmed,
                    request.cached_etag,
                    request.cached_payload,
                    false,
                    api_base,
                    Some(stop),
                ),
            )
            .await
            .unwrap_or_else(|_| Err("GitHub 仓库请求超时".to_string()));
            (idx, result.map_err(|_| RepoFetchError::Unavailable))
        }))
        .buffer_unordered(REPO_REST_CONCURRENCY)
        .collect()
        .await
    }

    /// 返回已有结论的仓库与需要改走 REST 的仓库。
    async fn fetch_repos_graphql(
        &self,
        token: Option<&str>,
        budget: Duration,
        requests: Vec<(usize, RepoFetchRequest)>,
        api_base: Option<&str>,
        stop: &BatchStop,
    ) -> (
        Vec<(usize, RepoFetchResult)>,
        Vec<(usize, RepoFetchRequest)>,
    ) {
        let (mut done, mut unresolved) = (Vec::with_capacity(requests.len()), Vec::new());
        let Some(token) = token.filter(|_| !requests.is_empty()) else {
            return (done, requests);
        };
        let client = crate::shared_http_client();
        let replies = query_repo_batch(&client, api_base, token, budget, &requests, stop).await;
        for ((idx, request), reply) in requests.into_iter().zip(replies) {
            let RepoFetchRequest {
                owner,
                repo,
                pre_confirmed,
                cached_payload,
                ..
            } = &request;
            let result = match reply {
                RepoReply::NotFound => {
                    done.push((idx, Err(RepoFetchError::NotFound)));
                    continue;
                }
                RepoReply::Unresolved => {
                    unresolved.push((idx, request));
                    continue;
                }
                RepoReply::Unavailable => {
                    Self::stale_repo_outcome(
                        &client,
                        owner,
                        repo,
                        cached_payload.as_deref(),
                        pre_confirmed.clone(),
                        false,
                        Some(token),
                    )
                    .await
                }
                RepoReply::Found(payload) => Self::build_summary_from_repo_json(
                    &client,
                    owner,
                    repo,
                    &payload,
                    pre_confirmed.clone(),
                    false,
                    Some(token),
                )
                .await
                .map(|item| RepoEtagFetchOutcome {
                    item,
                    is_explicitly_public: repo_payload_is_public(&payload),
                    cache_write: Some(RepoCacheWrite::Seed {
                        url: crate::github::github_repo_endpoint(owner, repo),
                        payload,
                    }),
                    touched_url: None,
                    is_stale: false,
                }),
            };
            done.push((idx, result.map_err(|_| RepoFetchError::Unavailable)));
        }
        (done, unresolved)
    }
}

#[cfg(test)]
#[path = "repo_batch_tests.rs"]
mod tests;
