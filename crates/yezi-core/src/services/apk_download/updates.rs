//! Manual release discovery never opens a detail or a binary URL. Only the
//! explicit picker can mint a selection key, and only package facts can prove
//! that an in-place upgrade is possible.
use super::{
    inventory::{managed, mapping_for, save, Managed, Visibility},
    *,
};
use crate::{
    models::UpdateRule,
    repositories::{
        detail_service::{
            release_checks, LightweightRelease, UpdateBatch, UpdateKind, UpdateTarget,
        },
        DetailSources,
    },
};
use futures_util::StreamExt;
use std::collections::{HashMap, HashSet};
use yezi_assets::android::ApkInventory;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    Found,
    Current,
    Skipped,
    Frozen,
    SourceChanged,
    Failed,
    RateLimited,
    NoCandidate,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Check {
    pub(super) status: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_rule: Option<Outcome>,
    pub(super) version: Option<String>,
    pub(super) release_repo: String,
}

impl Check {
    fn retained(row: &Managed, status: Outcome) -> Self {
        Self {
            status,
            before_rule: None,
            version: row.update.as_ref().and_then(|last| last.version.clone()),
            release_repo: row.release_repo.clone(),
        }
    }

    fn classify(
        row: &Managed,
        rule: Option<&UpdateRule>,
        release: &LightweightRelease,
        device: &AndroidDevice,
    ) -> Self {
        let Some(target) = release.target.as_ref().filter(|target| {
            release.remote_confirmed
                && !target.id.trim().is_empty()
                && target.id != "0"
                && target.app_id == row.app_id
                && target.repo == row.release_repo
                && !target.tag.trim().is_empty()
                && target.tag == release.tag
        }) else {
            return Self::retained(row, Outcome::Failed);
        };
        let Some(ids) = target.candidates.as_ref() else {
            return Self::retained(row, Outcome::Failed);
        };
        let mut distinct = HashSet::new();
        if !ids.keys().eq(release.asset_sizes.keys())
            || ids
                .values()
                .any(|id| id.trim().is_empty() || !distinct.insert(id))
        {
            return Self::retained(row, Outcome::Failed);
        }
        if !ApkInventory::has_candidate(&release.asset_sizes, &row.app_id, &device.abis) {
            return Self::retained(row, Outcome::NoCandidate);
        }
        // An explicit association has no proven release tag. In particular,
        // versionName is not authoritative for release or build ordering.
        let status = if release.tag == row.version
            && row.release_id.as_ref().is_none_or(|id| id == &target.id)
        {
            Outcome::Current
        } else {
            Outcome::Found
        };
        Self {
            status,
            before_rule: None,
            version: Some(release.tag.clone()),
            release_repo: target.repo.clone(),
        }
        .with_rule(rule)
    }

    fn with_rule(mut self, rule: Option<&UpdateRule>) -> Self {
        let original = self.before_rule.take().unwrap_or(self.status);
        self.status = if rule.is_some_and(|r| r.is_frozen) {
            Outcome::Frozen
        } else if matches!(original, Outcome::Found | Outcome::Current)
            && self
                .version
                .as_ref()
                .is_some_and(|tag| !yezi_model::version::update_allowed(tag, rule))
        {
            Outcome::Skipped
        } else {
            original
        };
        self.before_rule = (original != self.status).then_some(original);
        self
    }
}

enum Eligibility {
    Query(Option<UpdateRule>),
    Retain(Check),
}

fn eligibility(state: &AppState, row: &Managed) -> Result<Eligibility> {
    let rule = state
        .db()
        .map_err(|_| STORAGE)?
        .get_rule(&row.app_id)
        .map_err(|_| STORAGE)?;
    if rule.as_ref().is_some_and(|rule| rule.is_frozen) {
        return Ok(Eligibility::Retain(
            row.update
                .clone()
                .unwrap_or_else(|| Check::retained(row, Outcome::Frozen))
                .with_rule(rule.as_ref()),
        ));
    }
    match mapping_for(state, &row.app_id) {
        Ok(project) if project.package_name == row.package_name => {
            let repo = project.release_repo;
            if repo == row.release_repo {
                Ok(Eligibility::Query(rule))
            } else {
                Ok(Eligibility::Retain(Check {
                    release_repo: repo,
                    ..Check::retained(row, Outcome::SourceChanged)
                }))
            }
        }
        _ => Ok(Eligibility::Retain(Check::retained(row, Outcome::Failed))),
    }
}

// The last discovery is evidence only while its project mapping still holds.
pub(super) fn revalidate(state: &AppState, row: &mut Managed) -> Result<bool> {
    let Some(last) = row.update.clone() else {
        return Ok(false);
    };
    let next = match eligibility(state, row)? {
        Eligibility::Retain(blocked) => Some(blocked),
        Eligibility::Query(rule) => {
            let check = last.with_rule(rule.as_ref());
            match check.status {
                Outcome::SourceChanged => Some(Check::retained(row, Outcome::Failed)),
                Outcome::Frozen => None,
                Outcome::Skipped if check.before_rule.is_none() => {
                    Some(Check::retained(row, Outcome::Failed))
                }
                _ => Some(check),
            }
        }
    };
    if row.update == next {
        return Ok(false);
    }
    row.update = next;
    Ok(true)
}

impl CoreRuntime {
    pub async fn check_apk_updates(
        &self,
        device: impl Future<Output = Result<AndroidDevice>>,
        installer: impl install::ApkInstaller,
    ) -> Result<()> {
        self.check_after(
            device,
            DetailSources::default(),
            self.apk_installs(installer),
        )
        .await
    }

    async fn check_after<T>(
        &self,
        device: impl Future<Output = Result<AndroidDevice>>,
        sources: DetailSources<'_>,
        inventory: impl Future<Output = Result<T>>,
    ) -> Result<()> {
        // Claim the check before any native capability, ABI or package query.
        let mut generation = self
            .install_access(|_, r| {
                r.check_generation.send_modify(|n| *n += 1);
                Ok(r.check_generation.subscribe())
            })
            .await?;
        let device = tokio::select! {
            biased;
            _ = generation.changed() => return Ok(()),
            device = device => device?,
        };
        if device.abis.is_empty() || device.system_version.trim().is_empty() {
            return Err("device_unknown");
        }
        inventory.await?;
        if generation.has_changed().unwrap_or(true) {
            return Ok(());
        }
        let (mut batch, observed, ids) = self
            .install_access(|state, _| {
                let batch =
                    UpdateBatch::new(state, true, UpdateKind::Android).map_err(|_| STORAGE)?;
                let mut observed = HashMap::new();
                let mut ids = Vec::new();
                for row in managed(state)?
                    .into_iter()
                    .filter(|m| m.visibility == Visibility::Confirmed)
                {
                    if matches!(eligibility(state, &row)?, Eligibility::Query(_)) {
                        ids.push(row.app_id.clone());
                    }
                    observed.insert(row.package_name, row.id);
                }
                Ok((batch, observed, ids))
            })
            .await?;
        let state = &*self.state;
        let fetch = async {
            let (_, mut stream) = release_checks(state, sources, &mut batch, ids, |id| {
                Some(UpdateTarget { id, asset: None })
            })
            .await
            .map_err(|_| "unavailable")?;
            let mut replies = HashMap::new();
            while let Some((id, result)) = stream.next().await {
                replies.insert(id, result.and_then(|r| r.ok()));
            }
            Ok::<_, &'static str>(replies)
        };
        // Supersede outstanding HTTP work as well as the final inventory write.
        let replies = tokio::select! {
            biased;
            _ = generation.changed() => return Ok(()),
            replies = state.scope(fetch) => replies?,
        };
        self.install_access(move |state, r| {
            if generation.has_changed().unwrap_or(true) {
                return Ok(());
            }
            for mut row in managed(state)? {
                if row.visibility != Visibility::Confirmed
                    || observed.get(&row.package_name) != Some(&row.id)
                {
                    continue;
                }
                let check = match eligibility(state, &row)? {
                    Eligibility::Retain(blocked) => blocked,
                    Eligibility::Query(rule) => {
                        let db = state.db().map_err(|_| STORAGE)?;
                        batch.check(state, &db).map_err(|_| STALE)?;
                        if !batch.still_current(&db, &row.app_id).map_err(|_| STORAGE)? {
                            continue;
                        }
                        match replies.get(&row.app_id) {
                            Some(Some(release)) => {
                                Check::classify(&row, rule.as_ref(), release, &device)
                            }
                            Some(None) if batch.withdrawn(&row.app_id) => {
                                Check::retained(&row, Outcome::NoCandidate)
                            }
                            Some(None) if batch.rate_limited() => {
                                Check::retained(&row, Outcome::RateLimited)
                            }
                            Some(None) => Check::retained(&row, Outcome::Failed),
                            None => continue,
                        }
                    }
                };
                row.update = Some(check);
                save(state, &row)?;
                r.revision += 1;
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
