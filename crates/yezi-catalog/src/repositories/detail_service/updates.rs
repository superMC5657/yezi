//! 一轮检查共享凭据与限流状态。GitHub 批次失败时不回退到逐仓 REST。
use super::*;
pub use crate::github::update_releases::{UpdateKind, BATCH_SIZE};
use crate::github::{
    graphql::GqlError,
    update_releases::{self, Repository},
};
use futures_util::stream::{self, StreamExt};
use std::sync::{Mutex, MutexGuard};

pub struct UpdateTarget<'a> {
    pub id: &'a str,
    pub asset: Option<&'a str>,
}

pub struct UpdateBatch {
    session: Option<(RequestCredential, BatchStop)>,
    kind: UpdateKind,
    stopped: bool,
    limited: bool,
    revision: u64,
    stamps: Mutex<HashMap<String, ReleaseEvidence>>,
}

impl UpdateBatch {
    pub fn new(state: &dyn CatalogHost, manual: bool, kind: UpdateKind) -> crate::AppResult<Self> {
        let session = if manual {
            let auth = RequestCredential::github(state)?;
            let stop = BatchStop::new(state.catalog_ctx(), auth.key());
            Some((auth, stop))
        } else {
            None
        };
        Ok(Self {
            session,
            kind,
            stopped: false,
            limited: false,
            revision: state.catalog().projection_version().revision,
            stamps: Mutex::default(),
        })
    }

    pub fn check(&self, state: &dyn CatalogHost, db: &crate::db::Database) -> Result<(), String> {
        if db
            .catalog_projection_revision()
            .map_err(|e| e.to_string())?
            != self.revision
        {
            return Err(RELEASE_CACHE_MOVED.into());
        }
        self.session
            .as_ref()
            .map_or(Ok(()), |(auth, _)| auth.check(state, db))
    }

    fn stamps(&self) -> MutexGuard<'_, HashMap<String, ReleaseEvidence>> {
        self.stamps.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn withdrawn(&self, id: &str) -> bool {
        self.stamps()
            .get(id)
            .is_some_and(|stamp| stamp.tag.is_none())
    }

    pub fn rate_limited(&self) -> bool {
        self.limited
            || self
                .session
                .as_ref()
                .is_some_and(|(auth, stop)| auth.token().is_none() && stop.stopped())
    }

    /// 直到流式检查收尾时都不能让更早的回包覆盖已确认的新版本。
    pub fn still_current(&self, db: &crate::db::Database, id: &str) -> crate::AppResult<bool> {
        match self.stamps().get(id) {
            Some(stamp) => Ok(db
                .release_evidence(id)?
                .is_some_and(|now| !now.conflicts(stamp))),
            None => Ok(true),
        }
    }

    pub async fn resolve(
        &self,
        state: &dyn CatalogHost,
        sources: DetailSources<'_>,
        id: &str,
        reply: Option<LightweightRelease>,
    ) -> Result<LightweightRelease, String> {
        let clean = crate::forge::canonical_app_id(id)
            .ok_or_else(|| format!("无法识别的应用标识: {id}"))?;
        let session = self.session.as_ref().map(|(auth, stop)| (auth, stop));
        if let Some((auth, _)) = session {
            if auth.token().is_some() && non_github_coord(&clean).is_none() {
                return reply.ok_or_else(|| "本轮未能确认远端版本".to_owned());
            }
        }
        let result = resolve_release(
            state,
            sources,
            &clean,
            session.is_some(),
            self.kind,
            session,
        )
        .await;
        if matches!(&result,Err(message) if message==NO_RELEASE) {
            self.stamps()
                .insert(clean.clone(), ReleaseEvidence::default());
        }
        let result = result?;
        if result.remote_confirmed && non_github_coord(&clean).is_none() {
            self.stamps().insert(clean, result.evidence());
        }
        Ok(result)
    }

    pub async fn fetch(
        &mut self,
        state: &dyn CatalogHost,
        base: Option<&str>,
        targets: &[UpdateTarget<'_>],
    ) -> crate::AppResult<HashMap<String, LightweightRelease>> {
        let mut replies = HashMap::new();
        let Some((auth, _)) = &self.session else {
            return Ok(replies);
        };
        auth.check_current(state)?;
        if auth.token().is_none() || self.stopped {
            return Ok(replies);
        }
        let version = state.catalog().projection_version();
        let mut repos = Vec::new();
        for target in targets {
            let Some(id) = crate::forge::canonical_app_id(target.id) else {
                continue;
            };
            if non_github_coord(&id).is_some() {
                continue;
            }
            if let Ok(coord) = state.catalog().get_release_coordinates(&id) {
                repos.push(Repository {
                    id,
                    owner: coord.owner,
                    repo: coord.repo,
                    asset: target.asset,
                });
            }
        }
        for group in repos.chunks(BATCH_SIZE) {
            let before = {
                let db = state.db()?;
                auth.check(state, &db)?;
                group
                    .iter()
                    .map(|repo| db.release_evidence(&repo.id))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let response = update_releases::fetch(state, auth, base, group, self.kind).await;
            let db = state.db()?;
            auth.check(state, &db)?;
            let response = match response {
                Ok(reply) => reply,
                Err(GqlError::HttpStatus(500..=599)) => continue,
                Err(e) => {
                    self.limited = matches!(e, GqlError::RateLimited);
                    self.stopped = true;
                    break;
                }
            };
            self.limited = response.limited;
            self.stopped = response.limited;
            if !response.releases.is_empty() {
                let local = write_if_current(state, &db, version, || {
                    let mut local = Vec::new();
                    for (idx, row, private) in response.releases {
                        let id = &group[idx].id;
                        let incoming = row
                            .as_ref()
                            .map(LightweightRelease::evidence)
                            .unwrap_or_default();
                        if db.release_changed_since(id, before[idx].as_ref(), &incoming)? {
                            continue;
                        }
                        if !stage_release_evidence(state, &db, id, &incoming, crate::now_secs())? {
                            continue;
                        }
                        if private {
                            db.mark_release_private(id)?;
                        }
                        if state.catalog().is_local_only(id) {
                            local.push((id, incoming.clone()));
                        }
                        self.stamps().insert(id.clone(), incoming);
                        if let Some(row) = row {
                            replies.insert(id.clone(), row);
                        }
                    }
                    Ok(local)
                })?;
                let mut changed = false;
                for (id, release) in local {
                    changed |= publish_local_release(state, &db, id, &release);
                }
                if changed {
                    state.signals().notify_catalog_synced();
                }
            }
            if self.stopped {
                break;
            }
        }
        Ok(replies)
    }
}

/// Split requests by repository and bound REST concurrency across update surfaces.
pub async fn release_checks<'a, T: Send + 'a>(
    state: &'a dyn CatalogHost,
    sources: DetailSources<'a>,
    batch: &'a mut UpdateBatch,
    items: Vec<T>,
    target: for<'b> fn(&'b T) -> Option<UpdateTarget<'b>>,
) -> crate::AppResult<(
    &'a UpdateBatch,
    impl futures_util::Stream<Item = (T, Option<Result<LightweightRelease, String>>)> + 'a,
)> {
    let targets: Vec<_> = items.iter().filter_map(target).collect();
    let mut replies = batch
        .fetch(state, sources.github_api_base, &targets)
        .await?;
    let batch = &*batch;
    Ok((
        batch,
        stream::iter(items)
            .map(move |item| {
                let requested = target(&item).map(|t| (t.id.to_owned(), replies.remove(t.id)));
                async move {
                    let result = match requested {
                        Some((id, reply)) => Some(batch.resolve(state, sources, &id, reply).await),
                        None => None,
                    };
                    (item, result)
                }
            })
            .buffer_unordered(6),
    ))
}
