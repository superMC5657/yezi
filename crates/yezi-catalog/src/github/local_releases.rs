//! 分批读取本地库中公开仓库的正式发版信息，按别名隔离字段错误。
use super::graphql::{
    graphql_post_raw_with_timeout, rate_limited, repository_query, GraphqlClient,
};
use crate::{db::local_releases::LocalRelease, CatalogHost, RequestCredential};
use serde_json::Value;

const BATCH_SIZE: usize = 50;

fn parse_repo(id: &str, repo: &Value) -> Option<LocalRelease> {
    if repo.get("isPrivate")?.as_bool()? {
        return None;
    }
    let (tag, released_at) = match repo.get("latestRelease")? {
        Value::Null => (None, None),
        release => {
            let tag = release.get("tagName")?.as_str()?.trim();
            if tag.is_empty() {
                return None;
            }
            let published = release.get("publishedAt")?.as_str()?;
            let millis = crate::date_utils::parse_iso_timestamp_ms(published)?;
            (
                Some(tag.to_owned()),
                Some(crate::date_utils::format_epoch_secs_ymd(
                    millis.div_euclid(1000),
                )),
            )
        }
    };
    Some(LocalRelease {
        id: id.to_owned(),
        stars: repo.get("stargazerCount")?.as_u64()?,
        forks: repo.get("forkCount")?.as_u64()?,
        tag,
        released_at,
    })
}

fn batch_query(ids: &[String]) -> (String, Value) {
    let repos = ids.iter().enumerate().filter_map(|(i, id)| {
        let (owner, repo) = id.split_once('/')?;
        Some((i, owner, repo))
    });
    repository_query(
        repos,
        "isPrivate stargazerCount forkCount latestRelease { tagName publishedAt }",
    )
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
    let checked = crate::now_secs();
    for batch in ids.chunks(BATCH_SIZE) {
        auth.check_current(state)?;
        let (query, vars) = batch_query(batch);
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
            let alias = format!("r{i}");
            if errors.iter().any(|e| e["path"][0] == alias) {
                continue;
            }
            if let Some(row) = parse_repo(id, &body["data"][&alias]) {
                updates.push(row);
            }
        }
        if limited || !can_continue {
            break;
        }
    }
    if updates.is_empty() {
        return Ok(false);
    }
    let db = state.db()?;
    auth.check(state, &db)?;
    let refreshed = db.with_immediate_transaction(|| {
        if db.catalog_projection_revision()? != revision
            || !db.save_local_releases_in_tx(&updates, day, checked)?
        {
            return Ok(Vec::new());
        }
        let mut items = db.list_local_library_items()?;
        items.retain(|item| updates.iter().any(|row| row.id == item.id));
        Ok(items)
    })?;
    Ok(state.catalog().apply_local_releases(refreshed))
}
