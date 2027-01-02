mod selection;
use super::*;
use crate::event_stream::{BridgedEvent, CoreEventStream};
use crate::models::{AppDetail, ReadmeVariant};
use crate::services::{tests::sample_item, updates_check::inventory_tests::inventory_fixture};
use serde_json::json;

const ID: &str = "acme/widget";
const ORIGINAL: &str = "original README";
const LOCALIZED: &str = "本地化正文";

fn metadata(rt: &CoreRuntime, repo: &str, raw: &str, at: i64) {
    let (owner, name) = repo.split_once('/').unwrap();
    rt.state
        .db()
        .unwrap()
        .save_etag(
            &yezi_model::github_meta::github_repo_endpoint(owner, name),
            "ok",
            raw,
            at,
        )
        .unwrap();
}

fn public(rt: &CoreRuntime, repo: &str) {
    metadata(
        rt,
        repo,
        &json!({"full_name":repo,"private":false,"visibility":"public"}).to_string(),
        crate::now_secs(),
    );
}

fn readme(rt: &CoreRuntime) -> Reference {
    let detail = AppDetail {
        core: sample_item(ID).to_summary().core,
        changelog: String::new(),
        readme_markdown: ORIGINAL.into(),
        readme_variants: Some(vec![ReadmeVariant {
            lang: "zh".into(),
            path: "README.zh.md".into(),
            markdown: LOCALIZED.into(),
            read_at: None,
        }]),
        release_target: None,
        release: None,
        releases: vec![],
        cached_at: None,
        is_private: false,
        is_stale: None,
    };
    rt.state.db().unwrap().save_app_detail(ID, &detail).unwrap();
    Reference {
        app_id: ID.into(),
        kind: Kind::Readme,
        language: String::new(),
        digest: crate::sha256_digest_hex(ORIGINAL.as_bytes()),
        release_id: None,
        tag: None,
    }
}

#[tokio::test]
async fn readme_requires_fresh_matching_visibility_and_variant() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let mut r = readme(&rt);
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::MissingEvidence));
    for raw in [
        r#"{"full_name":"acme/widget"}"#,
        r#"{"full_name":"acme/widget","private":true,"visibility":"public"}"#,
        r#"{"full_name":"acme/widget","private":false,"visibility":"private"}"#,
        r#"{"full_name":"acme/widget","private":false,"visibility":"internal"}"#,
        r#"{"full_name":"acme/widget","private":"false"}"#,
        r#"{"full_name":"someone/else","private":false}"#,
        r#"{"private":false}"#,
        r#"{"full_name":"acme/widget","private":true}"#,
    ] {
        metadata(&rt, ID, raw, crate::now_secs());
        assert!(rt.plugin_reference(r.clone()).is_err(), "{raw}");
    }
    metadata(
        &rt,
        ID,
        r#"{"full_name":"acme/widget","visibility":"public"}"#,
        1,
    );
    assert!(rt.plugin_reference(r.clone()).is_err());
    public(&rt, ID);
    assert_eq!(rt.plugin_reference(r.clone()), Ok(r.clone()));
    assert_eq!(resolve(&rt.state, &r).unwrap().text, ORIGINAL);
    r.language = "zh".into();
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::Stale));
    r.digest = crate::sha256_digest_hex(LOCALIZED.as_bytes());
    assert_eq!(resolve(&rt.state, &r).unwrap().text, LOCALIZED);
    let mut wrong = r.clone();
    wrong.release_id = Some("42".into());
    assert!(rt.plugin_reference(wrong).is_err());
    metadata(
        &rt,
        "Acme/Widget",
        r#"{"full_name":"acme/widget","private":true}"#,
        crate::now_secs(),
    );
    assert!(rt.plugin_reference(r.clone()).is_err());
    public(&rt, "Acme/Widget");
    rt.state.db().unwrap().touch_app_detail(ID, 1).unwrap();
    assert!(rt.plugin_reference(r.clone()).is_err());
    readme(&rt);
    rt.state
        .db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "0")
        .unwrap();
    assert!(rt.plugin_reference(r).is_err());
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
    assert!(rt.shutdown().await);
}

#[tokio::test]
async fn changelog_requires_committed_matching_release_and_effective_repo() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, mut row) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    public(&rt, ID);
    let mut r = Reference {
        app_id: ID.into(),
        kind: Kind::Changelog,
        language: String::new(),
        digest: crate::sha256_digest_hex(row.item.changelog.as_bytes()),
        release_id: Some("42".into()),
        tag: Some(row.item.latest_version.clone()),
    };
    row.checked_at = crate::now_secs();
    rt.state.db().unwrap().save_update_check(&row).unwrap();
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::MissingEvidence));
    Arc::make_mut(&mut row.item).release_target = Some(
        serde_json::from_value(json!({
            "app_id":ID,"repo":ID,"id":"42","tag":"2.0.0"
        }))
        .unwrap(),
    );
    assert!(rt.plugin_reference(r.clone()).is_err());
    rt.state.db().unwrap().save_update_check(&row).unwrap();
    assert_eq!(rt.plugin_reference(r.clone()), Ok(r.clone()));
    let endpoint = yezi_model::github_meta::github_latest_release_endpoint("acme", "widget");
    rt.state
        .db()
        .unwrap()
        .save_etag(
            &endpoint,
            "edited",
            r#"{"tag_name":"2.0.0","id":42,"body":"different"}"#,
            crate::now_secs(),
        )
        .unwrap();
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::Stale));
    rt.state.db().unwrap().delete_etag(&endpoint).unwrap();
    let mixed = yezi_model::github_meta::github_latest_release_endpoint("Acme", "Widget");
    let at = row.checked_at;
    {
        let db = rt.state.db().unwrap();
        db.confirm_release(
            ID,
            &crate::db::release_evidence::ReleaseEvidence {
                release_id: Some("42".into()),
                tag: r.tag.clone(),
                ..Default::default()
            },
            at,
        )
        .unwrap();
        db.save_update_check(&row).unwrap();
    }
    let original = &row.item.changelog;
    for (id, tag, body) in [
        (42, "2.0.0", "edited"),
        (43, "2.0.0", original.as_str()),
        (42, "3.0.0", original.as_str()),
    ] {
        let raw = json!({"id":id,"tag_name":tag,"body":body}).to_string();
        rt.state
            .db()
            .unwrap()
            .save_etag(&mixed, "mixed", &raw, at)
            .unwrap();
        assert_eq!(rt.plugin_reference(r.clone()), Err(Error::Stale), "{raw}");
    }
    let matching = json!({"id":99,"node_id":"42","tag_name":"2.0.0","body":original}).to_string();
    rt.state
        .db()
        .unwrap()
        .save_etag(&mixed, "matching", &matching, at)
        .unwrap();
    assert!(rt.plugin_reference(r.clone()).is_ok());
    rt.state.db().unwrap().delete_etag(&mixed).unwrap();
    assert!(rt.plugin_reference(r.clone()).is_ok());
    r.release_id = Some("43".into());
    assert!(rt.plugin_reference(r.clone()).is_err());
    r.release_id = Some("42".into());
    let split = "other/build";
    let mut app = sample_item(ID);
    app.release_repo = Some(split.into());
    rt.state.catalog.update_items(vec![app]);
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::Stale));
    rt.state
        .db()
        .unwrap()
        .exec_write(
            "INSERT OR REPLACE INTO split_release_sources(app_id,target) VALUES (?1,?2)",
            [ID, split],
        )
        .unwrap();
    Arc::make_mut(
        Arc::make_mut(&mut row.item)
            .release_target
            .as_mut()
            .unwrap(),
    )
    .repo = split.into();
    rt.state.db().unwrap().save_update_check(&row).unwrap();
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::MissingEvidence));
    public(&rt, split);
    assert_eq!(resolve(&rt.state, &r).unwrap().repo, split);
    Arc::make_mut(&mut row.item).changelog = "new body".into();
    rt.state.db().unwrap().save_update_check(&row).unwrap();
    assert_eq!(rt.plugin_reference(r.clone()), Err(Error::Stale));
    r.digest = crate::sha256_digest_hex(row.item.changelog.as_bytes());
    assert!(rt.plugin_reference(r.clone()).is_ok());
    rt.state
        .db()
        .unwrap()
        .confirm_release(
            ID,
            &crate::db::release_evidence::ReleaseEvidence {
                tag: r.tag.clone(),
                release_id: Some("43".into()),
                ..Default::default()
            },
            crate::now_secs(),
        )
        .unwrap();
    rt.state.db().unwrap().save_update_check(&row).unwrap();
    assert!(rt.plugin_reference(r).is_err());
    assert!(rt.shutdown().await);
}

#[tokio::test]
async fn session_changes_even_on_repeated_login_and_mismatched_credentials_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let r = readme(&rt);
    public(&rt, ID);
    let provider = Content(Arc::downgrade(&rt.state));
    assert_eq!(provider.resolve(&r).unwrap().account, "anonymous");
    let user = crate::oauth::OAuthUser {
        login: "Acme".into(),
        avatar_url: String::new(),
        has_list_scope: true,
        has_org_scope: true,
        is_expired: false,
    };
    let login =
        || crate::services::oauth::store_oauth_login(&rt.state, "synthetic", Some(&user)).unwrap();
    login();
    let first = provider.resolve(&r).unwrap();
    assert_eq!(first.account, "github:acme");
    login();
    let second = provider.resolve(&r).unwrap();
    assert_ne!(first.session, second.session);
    *rt.state.github_token.lock().unwrap() = Some("mismatch".into());
    assert!(matches!(provider.resolve(&r), Err(Error::Identity)));
    *rt.state.github_token.lock().unwrap() = Some("synthetic".into());
    rt.notify_auth_expired();
    assert!(matches!(provider.resolve(&r), Err(Error::Identity)));
    login();
    tokio::task::yield_now().await;
    assert_eq!(provider.resolve(&r).unwrap().account, "github:acme");
    crate::services::oauth::revoke_manual_oauth_session(&rt.state).unwrap();
    assert_ne!(provider.resolve(&r).unwrap().session, second.session);
    assert!(rt.shutdown().await);
    assert!(matches!(provider.resolve(&r), Err(Error::Cancelled)));
    assert!(matches!(
        rt.plugins.dispatch(Action::Snapshot).await,
        Err(Error::Cancelled)
    ));
}

#[tokio::test]
async fn lag_recovery_discards_only_covered_plugin_revisions() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let hub = Arc::new(EventHub::new(2));
    let mut stream = CoreEventStream::from_hub(rt.clone(), &hub);
    let events = Revisions(Arc::downgrade(&hub));
    let revision = rt.plugins.revision();
    hub.emit(CoreEvent::CatalogSynced);
    events.changed(revision);
    events.changed(revision + 1);
    let Some(BridgedEvent::Resync { snapshot, .. }) = stream.next(|_| {}).await else {
        panic!("lag")
    };
    assert_eq!(snapshot.plugin_revision, revision);
    assert!(
        matches!(stream.try_event().unwrap().event,CoreEvent::PluginsChanged(n) if n==revision+1)
    );
    events.changed(revision);
    assert!(stream.try_event().is_none());
    assert!(rt.shutdown().await);
}

#[test]
fn reference_only_accepts_structured_identifiers() {
    let mut v = json!({"appId":ID,"kind":"readme","language":"","digest":"123"});
    let dto = serde_json::from_value::<Reference>(v.clone()).unwrap();
    assert_eq!(serde_json::to_value(dto).unwrap()["app_id"], ID);
    for field in ["text", "isPublic", "path", "app_id"] {
        v[field] = json!("untrusted");
        assert!(serde_json::from_value::<Reference>(v.clone()).is_err());
        v.as_object_mut().unwrap().remove(field);
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod managed;
