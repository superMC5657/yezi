//! 登录态的仓库搜索和 Star 列表。对外保留页码，内部用 GitHub 返回的游标续页。
use super::graphql::{graphql_post_raw, GqlError, GraphqlClient};
use super::repo_batch::{RepoMetadata, REPO_FIELDS};
use super::{CatalogService, GITHUB_API_BASE};
use crate::request_scope::CredentialKey;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) enum List<'a> {
    Search(&'a str),
    Starred(Option<&'a str>),
}

impl List<'_> {
    fn request(&self) -> (String, Value) {
        let connection = format!(
            "pageInfo {{ hasNextPage endCursor }} nodes @include(if: $rows) {{ ... on Repository {{ owner {{ login }} {REPO_FIELDS} }} }}"
        );
        let args = "$first:Int!, $after:String, $rows:Boolean!";
        match self {
            Self::Search(query) => (
                format!("query Search({args}, $query:String!) {{ search(type:REPOSITORY, query:$query, first:$first, after:$after) {{ {connection} }} }}"),
                json!({"query":format!("{} sort:stars-desc",query.trim())}),
            ),
            Self::Starred(user) => {
                let (extra, target, vars) = match user.map(str::trim).filter(|s|!s.is_empty()) {
                    Some(login) => (", $login:String!", "user(login:$login)", json!({"login":login})),
                    None => ("", "viewer", json!({})),
                };
                let field = "starredRepositories(first:$first, after:$after, orderBy:{field:STARRED_AT, direction:DESC})";
                (format!("query Starred({args}{extra}) {{ {target} {{ {field} {{ {connection} }} }} }}"),vars)
            }
        }
    }

    fn connection<'a>(&self, data: &'a Value) -> &'a Value {
        match self {
            Self::Search(_) => &data["search"],
            Self::Starred(Some(user)) if !user.trim().is_empty() => {
                &data["user"]["starredRepositories"]
            }
            Self::Starred(_) => &data["viewer"]["starredRepositories"],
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

#[derive(Default)]
pub(crate) struct ListCursors {
    cursors: Mutex<HashMap<CursorKey, (u32, String)>>,
    // GraphQL 响应不带 REST 验证器。整页回退按会话、查询、页大小与页码隔离。
    pages: Mutex<std::collections::VecDeque<(CursorKey, u32, ListPage)>>,
}

impl ListCursors {
    pub(crate) fn clear(&self) {
        self.pages.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.cursors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

#[derive(Clone)]
pub(crate) struct ListPage {
    pub rows: Vec<Value>,
    pub has_more: bool,
    pub stale: bool,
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
        let ctx = GraphqlClient {
            client: &crate::shared_http_client(),
            api_base: api_base.unwrap_or(GITHUB_API_BASE),
            token,
        };
        let (query, vars) = list.request();
        let key = CursorKey {
            auth: CredentialKey::current(Some(token)),
            list: format!("{}:{}", ctx.api_base, vars),
            size,
        };
        let result = self
            .fetch_list_page(ctx, list, query, vars, &key, page)
            .await;
        let mut pages = self
            .context
            .list_cursors
            .pages
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !key.auth.is_current() {
            return Err(GqlError::Unauthorized);
        }
        match result {
            Ok(fresh) => {
                pages.retain(|(k, p, _)| k != &key || *p < page);
                if pages.len() >= 64 {
                    pages.pop_front();
                }
                pages.push_back((key, page, fresh.clone()));
                Ok(fresh)
            }
            Err(
                err @ (GqlError::HttpStatus(404) | GqlError::Unauthorized | GqlError::Forbidden(_)),
            ) => {
                pages.retain(|(k, _, _)| k != &key);
                Err(err)
            }
            Err(err) => {
                let Some((_, _, cached)) = pages.iter().find(|(k, p, _)| k == &key && *p == page)
                else {
                    return Err(err);
                };
                Ok(ListPage {
                    stale: true,
                    ..cached.clone()
                })
            }
        }
    }

    async fn fetch_list_page(
        &self,
        ctx: GraphqlClient<'_>,
        list: List<'_>,
        query: String,
        mut vars: Value,
        key: &CursorKey,
        page: u32,
    ) -> Result<ListPage, GqlError> {
        let size = key.size;
        let cursors = &self.context.list_cursors.cursors;
        let mut after = {
            let mut cache = cursors.lock().unwrap_or_else(|e| e.into_inner());
            if page == 1 {
                cache.remove(key);
            }
            cache
                .get(key)
                .filter(|(next, _)| *next == page)
                .map(|(_, cursor)| cursor.clone())
        };
        // 进程重启或跨页跳转没有游标时，仅查询中间页的 pageInfo。
        let mut skip = if after.is_some() {
            0
        } else {
            page.saturating_sub(1).saturating_mul(size)
        };
        loop {
            vars["first"] = json!(if skip == 0 { size } else { skip.min(100) });
            vars["after"] = json!(after);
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
                graphql_post_raw(ctx, &query, vars.clone(), "repo-list").await?
            };
            if !key.auth.is_current() {
                return Err(GqlError::Unauthorized);
            }
            if let Some(error) = body["errors"].as_array().and_then(|errors| {
                errors.iter().find(|error| {
                    // 节点级错误仍允许消费同页的其他仓库，连接本身的错误必须向上传递。
                    !error["path"].as_array().is_some_and(|path| {
                        path.windows(2)
                            .any(|part| part[0] == "nodes" && part[1].is_u64())
                    })
                })
            }) {
                return Err(match error["type"].as_str() {
                    Some("NOT_FOUND") => GqlError::HttpStatus(404),
                    Some("FORBIDDEN") => GqlError::Forbidden("GitHub 列表不可访问".into()),
                    _ => invalid_page(),
                });
            }
            let data = list.connection(&body["data"]);
            let info = &data["pageInfo"];
            let has_more = info["hasNextPage"].as_bool().ok_or_else(invalid_page)?;
            let next = info["endCursor"].as_str().filter(|s| !s.is_empty());
            if has_more && (next.is_none() || after.as_deref() == next) {
                return Err(invalid_page());
            }
            if skip == 0 {
                let nodes = data["nodes"].as_array().ok_or_else(invalid_page)?;
                let rows: Vec<_> = nodes
                    .iter()
                    .filter_map(|node| Node::deserialize(node).ok())
                    .map(Node::payload)
                    .collect();
                if !nodes.is_empty() && rows.is_empty() {
                    return Err(invalid_page());
                }
                let mut cache = cursors.lock().unwrap_or_else(|e| e.into_inner());
                if !key.auth.is_current() {
                    return Err(GqlError::Unauthorized);
                }
                if let Some(cursor) = next.filter(|_| has_more) {
                    if cache.len() >= 128 {
                        cache.clear();
                    }
                    cache.insert(key.clone(), (page.saturating_add(1), cursor.to_owned()));
                } else {
                    cache.remove(key);
                }
                return Ok(ListPage {
                    rows,
                    has_more,
                    stale: false,
                });
            }
            if !has_more {
                return Ok(ListPage {
                    rows: Vec::new(),
                    stale: false,
                    has_more: false,
                });
            }
            if !can_page {
                return Err(GqlError::RateLimited);
            }
            after = next.map(str::to_owned);
            skip = skip.saturating_sub(100);
        }
    }
}
