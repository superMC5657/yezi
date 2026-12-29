//! Local-only catalog reads. Re-open the authoritative snapshot for every decision.
use super::*;
use crate::db::release_evidence::ReleaseEvidence;
use crate::github::CatalogItem;
use yezi_plugins::SelectionEvidence;

struct Catalog<'a> {
    db: &'a Database,
    rows: Vec<CatalogItem>,
    freshness: Freshness,
}

fn with_catalog<T>(state: &AppState, f: impl FnOnce(Catalog<'_>) -> Result<T>) -> Result<T> {
    if state.signals.tasks().cancellation().is_cancelled() {
        return Err(Error::Cancelled);
    }
    let db = state.db().map_err(|_| Error::Io)?;
    db.in_read_scope(|| {
        let rows = state.catalog.public_catalog_originals(&db)?;
        let freshness = Freshness {
            now: crate::now_secs(),
            ttl: db.get_detail_cache_ttl_minutes() * 60,
        };
        Ok(f(Catalog {
            db: &db,
            rows,
            freshness,
        }))
    })
    .map_err(|_| Error::Io)?
}

impl Catalog<'_> {
    fn item(&self, id: &str) -> Result<&CatalogItem> {
        self.rows
            .iter()
            .find(|item| item.id == id)
            .ok_or(Error::MissingEvidence)
    }

    fn eligible(&self, row: &CatalogItem) -> Result<(String, bool)> {
        if row.name.trim().is_empty()
            || row.id.contains(':')
            || crate::forge::canonical_app_id(&row.id).as_ref() != Some(&row.id)
        {
            return Err(Error::MissingEvidence);
        }
        let release = row
            .effective_release_repo()
            .map_err(|_| Error::MissingEvidence)?
            .to_ascii_lowercase();
        if self.db.release_source(&row.id).map_err(|_| Error::Io)? != release {
            return Err(Error::Stale);
        }
        // A trusted listing is public evidence. A contrary decision about either
        // repository wins, even if that decision came from a different cache key.
        let mut fresh = visibility(self.db, &row.id, &self.freshness)?;
        if row.id != release {
            fresh = visibility(self.db, &release, &self.freshness)?;
        }
        Ok((release, fresh))
    }
}

fn entry(item: &CatalogItem) -> CatalogEntry {
    CatalogEntry {
        id: item.id.clone(),
        name: item.name.clone(),
    }
}

pub(super) fn search(
    state: &AppState,
    current: &str,
    query: &str,
    mut start: usize,
    limit: usize,
) -> Result<CatalogPage> {
    with_catalog(state, |catalog| {
        let pinned = catalog.item(current)?;
        catalog.eligible(pinned)?;
        let mut result = CatalogPage {
            current: entry(pinned),
            items: Vec::new(),
            has_more: false,
        };
        // The menu checks only the pinned entry before enabling any commands.
        if limit == 0 {
            return Ok(result);
        }
        let query = query.trim().to_lowercase();
        for row in &catalog.rows {
            if row.id == current {
                continue;
            }
            if !query.is_empty()
                && ![&row.id, &row.name, &row.description]
                    .into_iter()
                    .chain(row.description_en.iter())
                    .chain(&row.aliases)
                    .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            match catalog.eligible(row) {
                Ok(_) => (),
                Err(Error::Io) => return Err(Error::Io),
                Err(_) => continue,
            }
            if start > 0 {
                start -= 1;
                continue;
            }
            if result.items.len() == limit {
                result.has_more = true;
                break;
            }
            result.items.push(entry(row));
        }
        Ok(result)
    })
}

fn platforms(row: &CatalogItem) -> Option<Vec<String>> {
    let mut result = Vec::new();
    for value in &row.platforms {
        let label = match value.trim().to_ascii_lowercase().as_str() {
            "windows" => "Windows",
            "linux" => "Linux",
            "macos" => "macOS",
            "android" => "Android",
            "ios" => "iOS",
            _ => continue,
        }
        .to_string();
        if !result.contains(&label) {
            result.push(label);
        }
    }
    (!result.is_empty()).then_some(result)
}

impl Catalog<'_> {
    fn latest(&self, id: &str, repo: &str) -> Result<Option<ReleaseEvidence>> {
        let mut seen: Option<ReleaseEvidence> = None;
        for (raw, checked) in self
            .db
            .latest_release_payloads(repo)
            .map_err(|_| Error::Io)?
        {
            if !self.freshness.contains(checked) {
                continue;
            }
            let Some(candidate) = ReleaseEvidence::from_public_rest(&raw, checked) else {
                return Ok(None);
            };
            let Some(release_id) = &candidate.release_id else {
                return Ok(None);
            };
            if release_id.trim().is_empty()
                || self
                    .db
                    .public_release_conflicts(id, checked, &candidate)
                    .map_err(|_| Error::Io)?
                || seen.as_ref().is_some_and(|old| old.conflicts(&candidate))
            {
                return Ok(None);
            }
            seen = Some(candidate);
        }
        Ok(seen.filter(|r| {
            r.tag
                .as_deref()
                .is_some_and(CatalogItem::is_concrete_version)
        }))
    }

    fn project(&self, id: &str) -> Result<PublicApp> {
        let row = self.item(id)?;
        let (release_repo, fresh) = self.eligible(row)?;
        let latest = if fresh {
            self.latest(id, &release_repo)?
        } else {
            None
        };
        let license = row.license.trim();
        Ok(PublicApp {
            id: row.id.clone(),
            name: row.name.clone(),
            release_repo,
            license: CatalogItem::is_concrete_license(license).then(|| license.to_owned()),
            description: row.description.clone(),
            description_en: row.description_en.clone(),
            release_id: latest.as_ref().and_then(|r| r.release_id.clone()),
            published_at: latest.as_ref().and_then(|r| r.published_at),
            latest_version: latest.and_then(|r| r.tag),
            platforms: platforms(row),
        })
    }
}

pub(super) fn project(state: &AppState, ids: &[String]) -> Result<SelectionEvidence> {
    with_catalog(state, |catalog| {
        let (account, generation) = account(state, catalog.db)?;
        let apps = ids
            .iter()
            .map(|id| catalog.project(id))
            .collect::<Result<_>>()?;
        if state.signals.active_auth_generation(
            state
                .github_token
                .lock()
                .map_err(|_| Error::Identity)?
                .as_deref(),
        ) != Some(generation)
        {
            return Err(Error::Identity);
        }
        Ok(SelectionEvidence {
            account,
            session: format!("{}:{generation}", state.signals.instance_id()),
            apps,
        })
    })
}
