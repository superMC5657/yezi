use super::*;
use crate::github::{
    catalog_service::{CatalogSnapshot, CatalogVia},
    CatalogItem,
};

const OTHER: &str = "sample/other";

pub(super) fn publish(rt: &CoreRuntime, rows: Vec<CatalogItem>) {
    let db = rt.state.db().unwrap();
    let url = crate::config::ProjectConfig::default()
        .catalog
        .default_source_url;
    let snapshot = CatalogSnapshot {
        url: url.clone(),
        items: rows,
        etag: None,
        via: CatalogVia::Direct,
    };
    db.with_immediate_transaction(|| {
        rt.state
            .catalog
            .reconcile_sources(&db, Some(&url), &[], &[snapshot])
    })
    .unwrap();
}

fn catalog(current: &str, query: &str, page: u32) -> Action {
    Action::Catalog {
        current: current.into(),
        query: query.into(),
        page,
    }
}

#[tokio::test]
async fn search_only_lists_eligible_originals_with_a_required_current_application() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let mut rows = vec![
        sample_item(ID),
        sample_item(OTHER),
        sample_item("sample/hidden"),
    ];
    rows[0].name = "甲".into();
    rows[1].name = "乙".into();
    rows[1].aliases = vec!["Custom Alias".into()];
    rows.extend((0..25).map(|n| sample_item(&format!("page/item{n}"))));
    publish(&rt, rows);
    metadata(
        &rt,
        "sample/hidden",
        r#"{"full_name":"sample/hidden","private":true}"#,
        crate::now_secs(),
    );
    let mut draft = sample_item("draft/unpublished");
    draft.name = "Custom Alias".into();
    rt.state
        .db()
        .unwrap()
        .upsert_custom_app_payload(&draft)
        .unwrap();

    let context = |current: &str| Action::CatalogContext {
        current: current.into(),
    };
    assert!(matches!(
        rt.plugins.dispatch(context(ID)).await,
        Ok(Reply::Done)
    ));
    for term in ["sample", "乙", " custom ALIAS "] {
        let Reply::Catalog(found) = rt.plugins.dispatch(catalog(ID, term, 0)).await.unwrap() else {
            panic!()
        };
        assert_eq!(found.current.name, "甲");
        assert!(!found.has_more);
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].id, OTHER);
        assert_eq!(found.items[0].name, "乙");
    }
    let mut ids = Vec::new();
    for page in 0..10 {
        let Reply::Catalog(found) = rt.plugins.dispatch(catalog(ID, "", page)).await.unwrap()
        else {
            panic!()
        };
        assert!(!found.items.is_empty());
        ids.extend(found.items.iter().map(|row| row.id.clone()));
        if !found.has_more {
            assert!(page > 0);
            break;
        }
    }
    assert_eq!(ids.len(), 26);
    assert_eq!(
        ids.into_iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        26
    );
    for current in [
        "sample/hidden",
        "draft/unpublished",
        "acme/WIDGET",
        "launchpad/only",
    ] {
        assert!(rt.plugins.dispatch(context(current)).await.is_err());
        assert!(rt.plugins.dispatch(catalog(current, "", 0)).await.is_err());
    }
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
    assert!(rt.shutdown().await);
}

fn latest(rt: &CoreRuntime, repo: &str, tag: &str, at: i64) {
    let (owner, name) = repo.split_once('/').unwrap();
    rt.state
        .db()
        .unwrap()
        .save_etag(
            &yezi_model::github_meta::github_latest_release_endpoint(owner, name),
            "v1",
            &json!({"tag_name":tag,"id":42,"draft":false,"prerelease":false}).to_string(),
            at,
        )
        .unwrap();
}

#[tokio::test]
async fn projection_keeps_original_public_fields_and_requires_current_effective_release_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let repo = "sample/releases";
    let mut a = sample_item(ID);
    a.name = "甲".into();
    a.release_repo = Some(repo.into());
    a.platforms = vec![
        "windows".into(),
        "other".into(),
        "Linux".into(),
        "Windows".into(),
    ];
    a.default_version = "1.5".into();
    let mut b = sample_item(OTHER);
    b.name = "乙".into();
    b.license = "MPL-2.0".into();
    publish(&rt, vec![a.clone(), b.clone()]);
    let provider = Content(Arc::downgrade(&rt.state));
    let get = || provider.project(&[ID.into(), OTHER.into()]);
    let now = crate::now_secs();
    public(&rt, ID);
    public(&rt, repo);
    latest(&rt, ID, "1.5", now);
    latest(&rt, repo, "2.1", 1);
    assert_eq!(get().unwrap().apps[0].latest_version, None);
    latest(&rt, repo, "2.1", now);
    let evidence = get().unwrap();
    let [a1, b1] = evidence.apps.as_slice() else {
        panic!()
    };
    assert_eq!(a1.id, ID);
    assert_eq!(a1.name, "甲");
    assert_eq!(a1.license.as_deref(), Some("MIT"));
    assert_eq!(a1.release_repo, repo);
    assert_eq!(a1.latest_version.as_deref(), Some("2.1"));
    assert_eq!(a1.platforms.as_ref().unwrap(), &["Windows", "Linux"]);
    assert_eq!(b1.name, "乙");
    assert_eq!(b1.license.as_deref(), Some("MPL-2.0"));
    assert_eq!(b1.latest_version, None);
    assert_eq!(b1.platforms, None);
    assert!(provider
        .project(&["ACME/Widget".into(), OTHER.into()])
        .is_err());
    latest(&rt, "Sample/Releases", "conflict", now);
    assert_eq!(get().unwrap().apps[0].latest_version, None);
    metadata(
        &rt,
        repo,
        r#"{"full_name":"sample/releases","private":true}"#,
        now,
    );
    assert!(get().is_err());
    a.release_repo = Some("sample/other-releases".into());
    b.license = "NOASSERTION".into();
    publish(&rt, vec![a, b]);
    let next = get().unwrap();
    assert_eq!(next.apps[0].latest_version, None);
    assert_eq!(next.apps[1].license, None);
    metadata(
        &rt,
        ID,
        r#"{"full_name":"acme/widget","visibility":"internal"}"#,
        now,
    );
    assert!(get().is_err());
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
    assert!(rt.shutdown().await);
}

#[tokio::test]
async fn a_withdrawn_or_reissued_release_cannot_survive_in_the_public_projection() {
    use crate::db::release_evidence::ReleaseEvidence;
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    publish(&rt, vec![sample_item(ID), sample_item(OTHER)]);
    public(&rt, ID);
    let now = crate::now_secs();
    let provider = Content(Arc::downgrade(&rt.state));
    let version = || {
        provider
            .project(&[ID.into(), OTHER.into()])
            .unwrap()
            .apps
            .remove(0)
            .latest_version
    };
    latest(&rt, ID, "2.1", now - 2);
    assert_eq!(version().as_deref(), Some("2.1"));
    let changed = ReleaseEvidence {
        tag: Some("2.1".into()),
        release_id: Some("43".into()),
        ..Default::default()
    };
    rt.state
        .db()
        .unwrap()
        .confirm_release(ID, &changed, now - 1)
        .unwrap();
    assert_eq!(
        version(),
        None,
        "the public REST response belongs to an earlier publication"
    );
    latest(&rt, ID, "2.2", now);
    assert_eq!(version().as_deref(), Some("2.2"));
    rt.state
        .db()
        .unwrap()
        .confirm_release(ID, &ReleaseEvidence::default(), now)
        .unwrap();
    assert_eq!(version(), None);
    assert!(rt.shutdown().await);
}

#[tokio::test]
async fn public_version_requires_consistent_publication_dates_and_release_flags() {
    use crate::db::release_evidence::ReleaseEvidence;
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    publish(&rt, vec![sample_item(ID), sample_item(OTHER)]);
    public(&rt, ID);
    let now = crate::now_secs();
    let provider = Content(Arc::downgrade(&rt.state));
    let version = || {
        provider
            .project(&[ID.into(), OTHER.into()])
            .unwrap()
            .apps
            .remove(0)
            .latest_version
    };
    let (owner, repo) = ID.split_once('/').unwrap();
    let endpoint = yezi_model::github_meta::github_latest_release_endpoint(owner, repo);
    let save = |data: &serde_json::Value, checked| {
        rt.state
            .db()
            .unwrap()
            .save_etag(&endpoint, "response", &data.to_string(), checked)
            .unwrap()
    };
    let mut release = json!({"id":42,"tag_name":"2.1","draft":false,"prerelease":false,"published_at":"2025-01-01T00:00:00Z"});
    save(&release, now - 2);
    assert_eq!(version().as_deref(), Some("2.1"));
    release["published_at"] = json!("2025-01-02T00:00:00Z");
    rt.state
        .db()
        .unwrap()
        .confirm_release(
            ID,
            &ReleaseEvidence::from_rest(&release.to_string()).unwrap(),
            now - 1,
        )
        .unwrap();
    assert_eq!(
        version(),
        None,
        "the tag and node ID survived republication"
    );
    save(&release, now);
    assert_eq!(version().as_deref(), Some("2.1"));
    for (field, value) in [
        ("draft", json!("yes")),
        ("prerelease", json!(1)),
        ("published_at", json!("invalid")),
        ("published_at", json!("2099-01-01T00:00:00Z")),
    ] {
        let mut invalid = release.clone();
        invalid[field] = value;
        save(&invalid, now);
        assert_eq!(version(), None, "untrusted {field}");
    }
    assert!(rt.shutdown().await);
}
