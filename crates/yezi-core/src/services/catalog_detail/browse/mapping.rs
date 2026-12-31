use crate::db::{custom_apps::is_local_library_entry, CustomAppEntry};
use crate::github::CatalogItem;
use crate::{AppError, AppResult, AppState};

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PackageSource {
    Official,
    Local,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
pub(in crate::services) struct PackageMapping {
    pub name: String,
    pub source: PackageSource,
}

// A local confirmation belongs to one revision and is separate from the
// portable catalog payload. Neither a draft nor its identifiers imply consent.
struct LocalConfirmation<'a> {
    app_id: &'a str,
    release_repo: &'a str,
    package: &'a str,
    version_token: &'a str,
}

fn package<'a>(item: &'a CatalogItem, app_id: &str, release_repo: &str) -> Option<&'a str> {
    if item.id != app_id
        || !format!("{}/{}", item.owner, item.repo).eq_ignore_ascii_case(app_id)
        || !item
            .effective_release_repo()
            .ok()?
            .eq_ignore_ascii_case(release_repo)
    {
        return None;
    }
    let [name] = item.identifiers.get("android")?.as_slice() else {
        return None;
    };
    (name.contains('.')
        && name.split('.').all(|part| {
            let mut chars = part.bytes();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == b'_')
        }))
    .then_some(name)
}

fn checked_local(
    entry: &CustomAppEntry,
    app_id: &str,
    release_repo: &str,
    check: &LocalConfirmation<'_>,
) -> Option<PackageMapping> {
    let name = package(&entry.item, app_id, release_repo)?;
    (is_local_library_entry(entry)
        && entry.id == app_id
        && check.app_id == app_id
        && check.release_repo == release_repo
        && check.package == name
        && !check.version_token.is_empty()
        && check.version_token == entry.version_token)
        .then(|| PackageMapping {
            name: name.into(),
            source: PackageSource::Local,
        })
}

pub(in crate::services) fn resolve(
    state: &AppState,
    app_id: &str,
    release_repo: &str,
) -> AppResult<Option<PackageMapping>> {
    resolve_with_confirmation(state, app_id, release_repo, None)
}

fn resolve_with_confirmation(
    state: &AppState,
    app_id: &str,
    release_repo: &str,
    check: Option<&LocalConfirmation<'_>>,
) -> AppResult<Option<PackageMapping>> {
    let db = state.db()?;
    let (current_repo, mapping) = db.in_read_scope(|| {
        let current = db.release_source(app_id)?;
        let mapping = if let Some(item) = db.get_catalog_app(app_id)? {
            let Some(name) = package(&item, app_id, release_repo) else {
                return Ok((current, None));
            };
            Some(PackageMapping {
                name: name.into(),
                source: PackageSource::Official,
            })
        } else if let Some(check) = check {
            db.get_custom_app(app_id)?
                .and_then(|entry| checked_local(&entry, app_id, release_repo, check))
        } else {
            None
        };
        let Some(mapping) = mapping else {
            return Ok((current, None));
        };
        // Only the active original snapshot can attest an official mapping.
        // Merged rows may include local edits, extras or mirror supplements.
        let originals = state.catalog.public_catalog_originals(&db)?;
        let original = originals.iter().find(|item| item.id == app_id);
        let valid = match original {
            Some(item) => {
                mapping.source == PackageSource::Official
                    && package(item, app_id, release_repo) == Some(mapping.name.as_str())
            }
            None => mapping.source == PackageSource::Local,
        };
        let conflict = originals.iter().any(|item| {
            item.id != app_id
                && item
                    .identifiers
                    .get("android")
                    .is_some_and(|ids| ids.contains(&mapping.name))
        });
        Ok((current, (valid && !conflict).then_some(mapping)))
    })?;
    if current_repo != release_repo {
        return Err(AppError::ReleaseChanged);
    }
    Ok(mapping)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::catalog_service::{CatalogSnapshot, CatalogVia};
    use crate::services::tests::sample_item;
    use yezi_model::runtime_policy::DEFAULT_CATALOG_SOURCE_URL as OFFICIAL;

    const APP: &str = "acme/tool";
    const REPO: &str = "builds/release";
    const NAME: &str = "org.example.tool";

    fn state(dir: &tempfile::TempDir) -> AppState {
        let db = crate::db::Database::open(dir.path().join("catalog.db")).unwrap();
        let catalog = crate::github::CatalogService::new_empty();
        AppState::test_with_dir(db, catalog, dir.path().into())
    }

    fn item(id: &str) -> CatalogItem {
        let mut item = sample_item(id);
        item.description = "Tool".into();
        item.homepage = Some("https://example.invalid".into());
        item.platforms.push("android".into());
        item.identifiers.insert("android".into(), vec![NAME.into()]);
        item
    }

    fn publish(state: &AppState, url: &str, rows: Vec<CatalogItem>, via: CatalogVia) {
        let db = state.db().unwrap();
        let updates = if rows.is_empty() {
            vec![]
        } else {
            vec![CatalogSnapshot {
                url: url.into(),
                items: rows,
                etag: None,
                via,
            }]
        };
        db.with_immediate_transaction(|| {
            state
                .catalog
                .reconcile_sources(&db, Some(url), &[], &updates)
        })
        .unwrap();
        state.catalog.sync_from_db(&db).unwrap();
    }

    #[test]
    fn android_mapping_seed_and_official_source_follow_the_active_repository() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir);
        let localsend = "localsend/localsend";
        publish(&state, OFFICIAL, vec![], CatalogVia::Direct);
        assert_eq!(
            resolve(&state, localsend, localsend).unwrap(),
            Some(PackageMapping {
                name: "org.localsend.localsend_app".into(),
                source: PackageSource::Official,
            })
        );

        let mut row = item(APP);
        row.release_repo = Some(REPO.into());
        publish(&state, OFFICIAL, vec![row.clone()], CatalogVia::Direct);
        assert_eq!(resolve(&state, APP, REPO).unwrap().unwrap().name, NAME);
        assert!(resolve(&state, localsend, localsend).unwrap().is_none());
        assert!(resolve(&state, REPO, REPO).unwrap().is_none());
        row.release_repo = None;
        row.identifiers
            .insert("android".into(), vec!["org.new.tool".into()]);
        publish(&state, OFFICIAL, vec![row], CatalogVia::Direct);
        assert!(matches!(
            resolve(&state, APP, REPO),
            Err(AppError::ReleaseChanged)
        ));
        assert_eq!(
            resolve(&state, APP, APP).unwrap().unwrap().name,
            "org.new.tool"
        );
    }

    #[test]
    fn android_mapping_rejects_conflicts_malformed_names_extras_and_mirrors() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir);
        let unavailable = || assert!(resolve(&state, APP, APP).unwrap().is_none());
        unavailable();
        publish(
            &state,
            "https://extra.invalid",
            vec![item(APP)],
            CatalogVia::Direct,
        );
        unavailable();
        publish(&state, OFFICIAL, vec![item(APP)], CatalogVia::Mirror);
        unavailable();
        publish(
            &state,
            OFFICIAL,
            vec![item(APP), item("other/app")],
            CatalogVia::Direct,
        );
        unavailable();
        for names in [
            vec![NAME, "org.other"],
            vec!["tool"],
            vec!["org.bad-name"],
            vec!["org..tool"],
            vec!["org.1tool"],
        ] {
            let mut row = item(APP);
            row.identifiers.insert(
                "android".into(),
                names.into_iter().map(str::to_owned).collect(),
            );
            publish(&state, OFFICIAL, vec![row], CatalogVia::Direct);
            unavailable();
        }
    }

    #[test]
    fn android_mapping_local_requires_explicit_confirmation_for_this_library_revision() {
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir);
        let mut row = item(APP);
        row.release_repo = Some(REPO.into());
        let draft = state
            .catalog
            .save_custom_draft(&state.db().unwrap(), row.clone())
            .unwrap();
        let mut check = LocalConfirmation {
            app_id: APP,
            release_repo: REPO,
            package: NAME,
            version_token: &draft.version_token,
        };
        assert!(checked_local(&draft, APP, REPO, &check).is_none());
        let entry = state
            .catalog
            .collect_local_app(&state.db().unwrap(), APP)
            .unwrap();
        assert!(resolve(&state, APP, REPO).unwrap().is_none());
        assert!(checked_local(&entry, APP, REPO, &check).is_none());
        check.version_token = &entry.version_token;
        let confirmed = || resolve_with_confirmation(&state, APP, REPO, Some(&check)).unwrap();
        assert_eq!(
            confirmed(),
            Some(PackageMapping {
                name: NAME.into(),
                source: PackageSource::Local
            })
        );
        for invalid in [
            LocalConfirmation {
                package: "org.other",
                ..check
            },
            LocalConfirmation {
                app_id: "other/app",
                ..check
            },
            LocalConfirmation {
                release_repo: APP,
                ..check
            },
        ] {
            assert!(checked_local(&entry, APP, REPO, &invalid).is_none());
        }
        state
            .catalog
            .save_custom_draft(&state.db().unwrap(), row)
            .unwrap();
        assert!(confirmed().is_none());
    }
}
