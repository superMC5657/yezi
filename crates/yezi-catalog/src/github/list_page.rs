//! 登录态的仓库搜索和 Star 列表。对外保留页码，内部用 GitHub 返回的游标续页。
mod history;
#[cfg(test)]
mod tests;

use super::graphql::{graphql_post_raw, GqlError, GraphqlClient};
use super::metrics::{Sample, Scene};
use super::repo_batch::{RepoMetadata, REPO_FIELDS};
use super::{CatalogService, GITHUB_API_BASE};
use crate::request_scope::CredentialKey;
pub(crate) use history::ListCursors;
use serde::Deserialize;
use serde_json::{json, Value};
use yezi_model::FetchErrorKind;
pub(crate) enum List<'a> {
    Search(&'a str),
    ViewerStarred,
    UserStarred(&'a str),
}

impl<'q> List<'q> {
    pub(crate) fn starred(login: Option<&'q str>) -> Self {
        match login.map(str::trim).filter(|s| !s.is_empty()) {
            Some(user) => Self::UserStarred(user),
            None => Self::ViewerStarred,
        }
    }

    fn variables(&self) -> Value {
        match self {
            Self::Search(query) => json!({"query":format!("{} sort:stars-desc",query.trim())}),
            Self::UserStarred(login) => json!({"login":login}),
            Self::ViewerStarred => json!({}),
        }
    }

    fn query(&self) -> String {
        let connection = format!(
            "pageInfo {{ hasNextPage endCursor }} nodes @include(if: $rows) {{ ... on Repository {{ owner {{ login }} {REPO_FIELDS} }} }}"
        );
        let args = "$first:Int!, $after:String, $rows:Boolean!";
        match self {
            Self::Search(_) => format!("query Search({args}, $query:String!) {{ rateLimit {{ cost }} search(type:REPOSITORY, query:$query, first:$first, after:$after) {{ {connection} }} }}"),
            Self::UserStarred(_) | Self::ViewerStarred => {
                let (extra, target) = if matches!(self, Self::UserStarred(_)) {
                    (", $login:String!", "user(login:$login)")
                } else {
                    ("", "viewer")
                };
                let field = "starredRepositories(first:$first, after:$after, orderBy:{field:STARRED_AT, direction:DESC})";
                format!("query Starred({args}{extra}) {{ rateLimit {{ cost }} {target} {{ {field} {{ {connection} }} }} }}")
            }
        }
    }

    fn connection<'a>(&self, data: &'a Value) -> &'a Value {
        match self {
            Self::Search(_) => &data["search"],
            Self::UserStarred(_) => &data["user"]["starredRepositories"],
            Self::ViewerStarred => &data["viewer"]["starredRepositories"],
        }
    }
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}
#[derive(Deserialize)]
struct Node {
    owner: Owner,
    #[serde(flatten)]
    repo: RepoMetadata,
}
impl Node {
    fn payload(self) -> Value {
        let full_name = format!("{}/{}", self.owner.login, self.repo.name);
        let mut row = self.repo.into_value();
        row["full_name"] = json!(full_name);
        row["owner"] = json!({"login": self.owner.login});
        row
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct CursorKey {
    auth: CredentialKey,
    list: String,
    size: u32,
}

/// 同一列表被新请求取代后，禁止旧请求在异步组卡结束时写回。
#[derive(Clone, Debug, Default)]
pub struct ListGeneration(Option<std::sync::Weak<()>>);

impl ListGeneration {
    pub(crate) fn record_rows(
        &self,
        scene: Scene,
        total: usize,
        cards: &[crate::db::RepoCardUpsert],
    ) {
        if self.0.is_some() {
            let missing = cards
                .iter()
                .filter(|card| {
                    card.is_private == Some(false)
                        && !card.confirmed_other
                        && card.summary.core.platforms.is_empty()
                })
                .count();
            scene.record(Sample::ListRows { total, missing });
        }
    }

    pub(crate) fn check(&self) -> crate::AppResult<()> {
        if self.0.as_ref().is_some_and(|g| g.upgrade().is_none()) {
            return Err("列表请求已过期".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct ListPage {
    pub rows: Vec<Value>,
    pub generation: ListGeneration,
    pub has_more: bool,
    pub stale: bool,
    /// 回退旧页时本次请求的失败。被更新请求取代的页没有失败，同样不算新鲜。
    pub failure: Option<GqlError>,
}

impl ListPage {
    /// 不能当作新鲜结果使用的原因。
    pub(crate) fn stale_reason(&self) -> Option<FetchErrorKind> {
        let reason = self.failure.as_ref().map(GqlError::kind);
        self.stale
            .then(|| reason.unwrap_or(FetchErrorKind::Unavailable))
    }
}

fn invalid_page() -> GqlError {
    GqlError::Other("GitHub 列表响应不完整".into())
}

impl CatalogService {
    pub(crate) async fn list_page(
        &self,
        list: List<'_>,
        token: &str,
        page: u32,
        size: u32,
        api_base: Option<&str>,
    ) -> Result<ListPage, GqlError> {
        if !(1..=100).contains(&size) {
            return Err(invalid_page());
        }
        let ctx = GraphqlClient {
            client: &crate::shared_http_client(),
            api_base: api_base.unwrap_or(GITHUB_API_BASE),
            token,
        };
        let vars = list.variables();
        let key = CursorKey {
            auth: CredentialKey::current(Some(token)),
            list: format!("{}:{}", ctx.api_base, vars),
            size,
        };
        let target = u64::from(page.saturating_sub(1)) * u64::from(size);
        let history = &self.context.list_cursors;
        let mut attempt = history.begin(&key, target);
        let result = self
            .fetch_list_page(ctx, list, vars, &key, target, &mut attempt)
            .await;
        history.finish(key, page, attempt, result)
    }

    async fn fetch_list_page(
        &self,
        ctx: GraphqlClient<'_>,
        list: List<'_>,
        mut vars: Value,
        key: &CursorKey,
        target: u64,
        attempt: &mut history::Attempt,
    ) -> Result<ListPage, GqlError> {
        let size = key.size;
        let scene = match list {
            List::Search(_) => Scene::Search,
            List::UserStarred(_) | List::ViewerStarred => Scene::Starred,
        };
        let query = list.query();
        let phase = if target == 0 {
            Scene::ListFirst
        } else {
            Scene::ListNext
        };
        if target > attempt.offset {
            scene.record(Sample::Jump {
                cold: attempt.offset == 0,
            });
        }
        loop {
            let skip = target - attempt.offset;
            let first = if skip == 0 {
                size
            } else {
                skip.min(100) as u32
            };
            vars["first"] = json!(first);
            vars["after"] = json!(attempt.after);
            vars["rows"] = json!(skip == 0);
            let (body, can_page) = {
                let _permit = self
                    .context
                    .repo_slots
                    .acquire()
                    .await
                    .map_err(|_| invalid_page())?;
                if !key.auth.is_current() {
                    return Err(GqlError::Unauthorized);
                }
                let request = graphql_post_raw(ctx, &query, vars.clone(), "repo-list");
                if skip > 0 {
                    Scene::ListSkip.list_phase(request).await?
                } else {
                    phase.list_phase(request).await?
                }
            };
            if !key.auth.is_current() {
                return Err(GqlError::Unauthorized);
            }
            if let Some(error) = body["errors"].as_array().and_then(|errors| {
                errors.iter().find(|error| {
                    // 节点级错误仍允许消费同页的其他仓库，连接本身的错误必须向上传递。
                    !error["path"].as_array().is_some_and(|path| {
                        if path.first().is_some_and(|field| field == "rateLimit") {
                            return true;
                        }
                        path.windows(2)
                            .any(|part| part[0] == "nodes" && part[1].is_u64())
                    })
                })
            }) {
                return Err(match error["type"].as_str() {
                    Some("NOT_FOUND") => GqlError::HttpStatus(404),
                    _ => super::graphql::permission_error(error).unwrap_or_else(invalid_page),
                });
            }
            let data = list.connection(&body["data"]);
            let info = &data["pageInfo"];
            let has_more = info["hasNextPage"].as_bool().ok_or_else(invalid_page)?;
            let next = info["endCursor"].as_str().filter(|s| !s.is_empty());
            if has_more && (next.is_none() || attempt.after.as_deref() == next) {
                return Err(invalid_page());
            }
            if skip == 0 {
                let nodes = data["nodes"].as_array().ok_or_else(invalid_page)?;
                let rows: Vec<_> = nodes
                    .iter()
                    .filter_map(|node| Node::deserialize(node).ok().map(Node::payload))
                    .collect();
                if !nodes.is_empty() && rows.is_empty() {
                    return Err(invalid_page());
                }
                if let Some(cursor) = next.filter(|_| has_more) {
                    attempt.advance(size, cursor);
                }
                return Ok(ListPage {
                    rows,
                    has_more,
                    generation: Default::default(),
                    stale: false,
                    failure: None,
                });
            }
            if !has_more {
                return Ok(ListPage {
                    rows: Vec::new(),
                    stale: false,
                    failure: None,
                    has_more: false,
                    generation: Default::default(),
                });
            }
            if !can_page {
                return Err(GqlError::RateLimited);
            }
            attempt.advance(first, next.ok_or_else(invalid_page)?);
        }
    }
}
