//! 已登录的手动更新检查。批次内按别名隔离错误，部分发布数据不能替换 REST 正文及其验证器。
use super::graphql::{
    graphql_post_raw_with_timeout, rate_limited, release_repository, repository_query, GqlError,
    GraphqlClient,
};
use super::metrics::Scene;
use crate::db::release_evidence::asset_digests;
use crate::repositories::detail_service::{parse_rfc3339_unix, LightweightRelease};
use crate::{CatalogHost, RequestCredential};
#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use std::collections::BTreeMap;

fn unique_ids<'a>(
    assets: impl Iterator<Item = (&'a str, Option<String>)>,
) -> Option<BTreeMap<String, String>> {
    let mut ids = BTreeMap::new();
    for (name, id) in assets {
        if name.is_empty()
            || ids
                .insert(name.to_owned(), id.filter(|id| !id.is_empty())?)
                .is_some()
        {
            return None;
        }
    }
    Some(ids)
}

pub(crate) fn rest_asset_ids(
    assets: &[super::models::GitHubAssetResponse],
) -> Option<BTreeMap<String, String>> {
    unique_ids(assets.iter().map(|a| {
        (
            a.name.as_str(),
            a.node_id
                .clone()
                .or_else(|| a.id.filter(|id| *id != 0).map(|id| id.to_string())),
        )
    }))
}

pub const BATCH_SIZE: usize = 50;

#[derive(Clone, Copy)]
pub enum UpdateKind {
    Installed,
    Android,
    Watched,
}

impl UpdateKind {
    fn needs_changelog(self) -> bool {
        matches!(self, Self::Installed)
    }
}

pub(crate) struct Repository<'a> {
    pub id: String,
    pub owner: String,
    pub repo: String,
    pub asset: Option<&'a str>,
}

pub(crate) struct Response {
    pub releases: Vec<(usize, Option<LightweightRelease>, bool)>,
    pub limited: bool,
}

pub(crate) async fn fetch(
    state: &dyn CatalogHost,
    auth: &RequestCredential,
    api_base: Option<&str>,
    group: &[Repository<'_>],
    kind: UpdateKind,
) -> Result<Response, GqlError> {
    debug_assert!(!group.is_empty() && group.len() <= BATCH_SIZE);
    let ctx = GraphqlClient {
        client: &crate::shared_http_client(),
        api_base: api_base.unwrap_or(super::GITHUB_API_BASE),
        token: auth.token().ok_or(GqlError::Unauthorized)?,
    };
    let fields = if matches!(kind, UpdateKind::Android) {
        "isPrivate latestRelease { id tagName publishedAt releaseAssets(first:100) { pageInfo { hasNextPage } nodes { id name size digest } } }"
    } else if kind.needs_changelog() {
        "isPrivate latestRelease { id tagName publishedAt description releaseAssets(first:100) { pageInfo { hasNextPage } nodes { id name digest } } }"
    } else {
        "isPrivate latestRelease { id tagName publishedAt }"
    };
    let (query, vars) = repository_query(
        group
            .iter()
            .enumerate()
            .map(|(i, c)| (i, c.owner.as_str(), c.repo.as_str())),
        fields,
    );
    let request = graphql_post_raw_with_timeout(
        ctx,
        &query,
        vars,
        "check_updates",
        super::http::api_timeout(),
    );
    let (body, can_continue) = auth
        .scope(state.signals(), Scene::Updates.track(request))
        .await?;
    let errors = body["errors"].as_array().map_or(&[][..], Vec::as_slice);
    let limited = !can_continue || rate_limited(&body);
    if errors
        .iter()
        .any(|e| e["path"][0].as_str().is_none() && !rate_limited(e))
    {
        return Err(if limited {
            GqlError::RateLimited
        } else {
            GqlError::Other("GraphQL 查询失败".into())
        });
    }
    let mut releases = Vec::new();
    for (i, repo) in group.iter().enumerate() {
        let Some(repository) = release_repository(&body, errors, i) else {
            continue;
        };
        let private = repository["isPrivate"] != false;
        match repository.get("latestRelease") {
            Some(Value::Null) => releases.push((i, None, private)),
            Some(value) => {
                if let Some(row) = parse_release(
                    value,
                    repo.asset,
                    kind,
                    &repo.id,
                    &format!("{}/{}", repo.owner, repo.repo),
                ) {
                    releases.push((i, Some(row), private));
                }
            }
            None => {}
        }
    }
    Ok(Response { releases, limited })
}

fn parse_release(
    release: &Value,
    asset: Option<&str>,
    kind: UpdateKind,
    app_id: &str,
    repo: &str,
) -> Option<LightweightRelease> {
    let tag = release["tagName"].as_str()?.trim();
    if tag.is_empty() {
        return None;
    }
    let published_at = match release.get("publishedAt")? {
        Value::Null => None,
        value => Some(parse_rfc3339_unix(value.as_str()?)?),
    };
    let body = if kind.needs_changelog() {
        match release.get("description")? {
            Value::Null => String::new(),
            value => value.as_str()?.to_owned(),
        }
    } else {
        String::new()
    };
    let mut digests = Default::default();
    let mut missing_asset = None;
    if let Some(name) = asset {
        let assets = &release["releaseAssets"];
        if assets["pageInfo"]["hasNextPage"].as_bool()? {
            return None;
        }
        let nodes = assets["nodes"].as_array()?;
        if nodes
            .iter()
            .any(|n| n["name"].as_str().is_none() || n.get("digest").is_none())
        {
            return None;
        }
        if !nodes.iter().any(|n| n["name"] == name) {
            missing_asset = Some(name.to_owned());
        }
        digests = asset_digests(&assets["nodes"]);
        digests.retain(|key, _| key == name);
    }
    let target = release["id"]
        .as_str()
        .filter(|_| !matches!(kind, UpdateKind::Watched))
        .map(|id| {
            let assets = &release["releaseAssets"];
            let candidates = assets["nodes"]
                .as_array()
                .filter(|_| assets["pageInfo"]["hasNextPage"] == false)
                .and_then(|nodes| {
                    unique_ids(nodes.iter().map(|n| {
                        (
                            n["name"].as_str().unwrap_or_default(),
                            n["id"]
                                .as_str()
                                .filter(|_| n.get("digest").is_some())
                                .map(str::to_owned),
                        )
                    }))
                });
            crate::models::ReleaseTarget {
                app_id: app_id.to_owned(),
                repo: repo.to_ascii_lowercase(),
                id: id.to_owned(),
                tag: tag.to_owned(),
                assets: None,
                default_asset: None,
                candidates,
                digests: asset_digests(&assets["nodes"]),
            }
            .into()
        });
    let asset_sizes = if matches!(kind, UpdateKind::Android) {
        release["releaseAssets"]["nodes"]
            .as_array()?
            .iter()
            .map(|n| Some((n["name"].as_str()?.to_owned(), n["size"].as_u64()?)))
            .collect::<Option<_>>()?
    } else {
        Default::default()
    };
    Some(LightweightRelease {
        asset_sizes,
        target,
        release_id: release["id"].as_str().map(str::to_owned),
        tag: tag.to_owned(),
        body,
        published_at,
        remote_confirmed: true,
        asset_digests: digests,
        missing_asset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_limit_never_turns_an_unresolved_alias_into_withdrawal() {
        let data =
            json!({"data":{"r0":{"latestRelease":null},"r1":{"latestRelease":{"tagName":"v2"}}}});
        let errors = [json!({"type":"RATE_LIMITED"})];
        assert!(release_repository(&data, &errors, 0).is_none());
        assert!(release_repository(&data, &errors, 1).is_some());
        assert!(release_repository(&data, &[], 0).unwrap()["latestRelease"].is_null());
    }

    #[test]
    fn reject_incomplete_asset_pages_and_ignore_ambiguous_or_invalid_digests() {
        let name = "widget.rpm";
        let asset = json!({"name":name, "digest":format!("sha256:{}", "b".repeat(64))});
        let mut release = json!({"tagName":"v1","publishedAt":null,"description":null,
            "releaseAssets":{"nodes":[asset,asset],"pageInfo":{"hasNextPage":false}}});
        let parse =
            |row: &Value| parse_release(row, Some(name), UpdateKind::Installed, "a/b", "a/b");
        assert!(parse(&release).unwrap().asset_digests.is_empty());
        release["releaseAssets"]["nodes"] = json!([{"name":name,"digest":"sha256:bad"}]);
        assert!(parse(&release).unwrap().asset_digests.is_empty());
        release["releaseAssets"]["pageInfo"]["hasNextPage"] = json!(true);
        assert!(parse(&release).is_none());
        assert!(parse(&Value::Null).is_none());
    }
}
