//! 分批读取本地库中公开仓库的正式发版信息，按别名隔离字段错误。
use super::graphql::{
    graphql_post_raw_with_timeout, rate_limited, release_repository, repository_query_with,
    GraphqlClient,
};
use super::update_releases::BATCH_SIZE;
use crate::{db::local_releases::LocalRelease, CatalogHost, RequestCredential};
use serde_json::Value;

fn parse_repo(id: &str, repo: &Value) -> Option<LocalRelease> {
    if repo.get("isPrivate")?.as_bool()? {
        return None;
    }
    let (tag, published_at) = match repo.get("latestRelease")? {
        Value::Null => (None, None),
        release => {
            let tag = release.get("tagName")?.as_str()?.trim();
            if tag.is_empty() {
                return None;
            }
            let published = match release.get("publishedAt")? {
                Value::Null => None,
                value => Some(
                    crate::date_utils::parse_iso_timestamp_ms(value.as_str()?)?.div_euclid(1000),
                ),
            };
            (Some(tag.to_owned()), published)
        }
    };
    Some(LocalRelease {
        id: id.to_owned(),
        stars: repo.get("stargazerCount")?.as_u64()?,
        forks: repo.get("forkCount")?.as_u64()?,
        tag,
        published_at,
        released_at: published_at.map(crate::date_utils::format_epoch_secs_ymd),
    })
}

fn batch_query(ids: &[String], targets: &[String]) -> (String, Value) {
    let repos = ids.iter().enumerate().filter_map(|(i, id)| {
        let (owner, repo) = id.split_once('/')?;
        Some((i, owner, repo))
    });
    repository_query_with(repos, "isPrivate", |i, _, _| {
        let mut fields = String::new();
        if i < targets.len() {
            fields.push_str(" stargazerCount forkCount");
        }
        if targets.contains(&ids[i]) {
            fields.push_str(" latestRelease { id tagName publishedAt }");
        }
        fields
    })
}

/// 不持锁等待网络。目录成员或会话在请求期间变化时，丢弃这一轮的结果。
/// 返回列表中可见的字段是否有变化。
pub async fn refresh_local_releases(
    state: &dyn CatalogHost,
    day: &str,
    api_base: &str,
) -> crate::AppResult<bool> {
    let auth = RequestCredential::github(state)?;
    let Some(token) = auth.token() else {
        return Ok(false);
    };
    let (revision, ids) = {
        let db = state.db()?;
        db.in_read_scope(|| {
            Ok((
                db.catalog_projection_revision()?,
                db.pending_local_releases(day)?,
            ))
        })?
    };
    if ids.is_empty() {
        return Ok(false);
    }
    let client = GraphqlClient {
        client: &crate::shared_http_client(),
        api_base,
        token,
    };
    let mut updates = Vec::new();
    let mut before = std::collections::HashMap::new();
    let mut stats = Vec::new();
    let mut release_ids = std::collections::HashMap::new();
    let mut remaining = ids.as_slice();
    while !remaining.is_empty() {
        let mut coords = Vec::new();
        let mut targets = Vec::new();
        for id in remaining {
            let coords_for_app = state.catalog().get_release_coordinates(id)?;
            let target =
                format!("{}/{}", coords_for_app.owner, coords_for_app.repo).to_ascii_lowercase();
            if coords.len()
                + usize::from(!coords.contains(id))
                + usize::from(target != *id && !coords.contains(&target))
                > BATCH_SIZE
            {
                break;
            }
            if !coords.contains(id) {
                coords.push(id.clone());
            }
            if !coords.contains(&target) {
                coords.push(target.clone());
            }
            targets.push(target);
        }
        let (batch, rest) = remaining.split_at(targets.len());
        remaining = rest;
        coords = batch.to_vec();
        for target in &targets {
            if !coords.contains(target) {
                coords.push(target.clone());
            }
        }
        auth.check_current(state)?;
        {
            let db = state.db()?;
            for id in batch {
                before.insert(id.as_str(), db.release_evidence(id)?);
            }
        }
        let (query, vars) = batch_query(&coords, &targets);
        let response = auth
            .scope(
                state.signals(),
                graphql_post_raw_with_timeout(
                    client,
                    &query,
                    vars,
                    "local_releases",
                    super::http::api_timeout(),
                ),
            )
            .await;
        let Ok((body, can_continue)) = response else {
            break;
        };
        let errors = body["errors"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let limited = rate_limited(&body);
        if errors
            .iter()
            .any(|e| e["path"][0].as_str().is_none() && !rate_limited(e))
        {
            break;
        }
        for (i, id) in batch.iter().enumerate() {
            let source = release_repository(&body, errors, i).filter(|r| r["isPrivate"] == false);
            let counts = source
                .and_then(|r| Some((r["stargazerCount"].as_u64()?, r["forkCount"].as_u64()?)));
            let index = coords.iter().position(|key| key == &targets[i]).unwrap();
            let Some(mut repo) = release_repository(&body, errors, index)
                .filter(|repo| repo["isPrivate"] == false && repo.get("latestRelease").is_some())
                .cloned()
            else {
                if let Some((stars, forks)) = counts {
                    stats.push((id, stars, forks));
                }
                continue;
            };
            let Some((stars, forks)) = counts.or_else(|| {
                state
                    .catalog()
                    .get_catalog_item(id)
                    .map(|item| (item.stars, item.forks))
            }) else {
                continue;
            };
            repo["stargazerCount"] = stars.into();
            repo["forkCount"] = forks.into();
            if let Some(row) = parse_repo(id, &repo) {
                if let Some(node) = repo["latestRelease"]["id"].as_str() {
                    release_ids.insert(id.clone(), node.to_owned());
                }
                updates.push(row);
            }
        }
        if limited || !can_continue {
            break;
        }
    }
    if updates.is_empty() && stats.is_empty() {
        return Ok(false);
    }
    let db = state.db()?;
    auth.check(state, &db)?;
    let refreshed = db.with_immediate_transaction(|| {
        if db.catalog_projection_revision()? != revision {
            return Ok(Vec::new());
        }
        let mut accepted = Vec::new();
        for (id, stars, forks) in &stats {
            db.save_local_stats_in_tx(id, *stars, *forks)?;
        }
        for row in updates {
            let incoming = crate::db::release_evidence::ReleaseEvidence {
                release_id: release_ids.get(&row.id).cloned(),
                tag: row.tag.clone(),
                published_at: row.published_at,
                ..Default::default()
            };
            if !db.release_changed_since(&row.id, before[row.id.as_str()].as_ref(), &incoming)? {
                accepted.push(row);
            }
        }
        if !db.save_local_releases_with_ids(&accepted, day, crate::now_secs(), &release_ids)?
            && stats.is_empty()
        {
            return Ok(Vec::new());
        }
        let mut items = db.list_local_library_items()?;
        items.retain(|item| {
            stats.iter().any(|(id, _, _)| **id == item.id)
                || accepted.iter().any(|row| row.id == item.id)
        });
        Ok(items)
    })?;
    Ok(state.catalog().apply_local_releases(refreshed))
}
