use super::*;
use crate::events::{CoreEvent, EventRecorder};
use crate::runtime::{BootstrapOptions, CoreRuntime};
use crate::services::oauth::store_oauth_login;
use crate::services::OAuthFacade;
use serde_json::json;
use std::sync::Arc;

fn fixture() -> OAuthFacade {
    OAuthFacade {
        state: Arc::new(AppState::test_with(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        )),
    }
}

fn challenge() -> DeviceStartResult {
    DeviceStartResult {
        device_code: "fixture-private".into(),
        user_code: "DEMO-CODE".into(),
        verification_uri: format!("{VERIFY}?untrusted=fixture-private"),
        expires_in: 900,
        interval: 5,
    }
}

fn user(login: &str) -> OAuthUser {
    OAuthUser {
        login: login.into(),
        avatar_url: "https://avatars.githubusercontent.com/u/1?v=4".into(),
        has_list_scope: true,
        has_org_scope: true,
        is_expired: false,
    }
}

fn accepted() -> DevicePollOutcome {
    DevicePollOutcome::Authorized {
        access_token: "fixture-access".into(),
    }
}

async fn read(api: &OAuthFacade) -> AccountSnapshot {
    api.mobile_account(AccountRequest::Read).await.unwrap()
}

async fn begin(api: &OAuthFacade) -> u64 {
    let r = read(api).await;
    start(&api.state, r.generation, r.attempt, "", async |client| {
        assert_eq!(client, oauth::default_oauth_client_id());
        Ok(challenge())
    })
    .await
    .unwrap();
    let r = read(api).await;
    assert_eq!(r.flow, AccountFlow::Waiting);
    r.attempt
}

async fn advance(secs: u64) {
    tokio::time::advance(Duration::from_secs(secs)).await;
}

async fn login(api: &OAuthFacade, name: &str) -> AccountSnapshot {
    let rev = begin(api).await;
    advance(5).await;
    tick(
        &api.state,
        rev,
        async |_, _| Ok(accepted()),
        async |_| Some(user(name)),
    )
    .await
    .unwrap();
    let result = read(api).await;
    assert_eq!(result.flow, AccountFlow::Authorized);
    assert_eq!(result.status, AccountStatus::SignedIn);
    assert!(api.verification(rev).is_none());
    assert!(!serde_json::to_string(&result).unwrap().contains("fixture-"));
    result
}

#[tokio::test(start_paused = true)]
async fn abort_fences_its_start_in_either_ipc_order_without_cancelling_a_newer_attempt() {
    let api = fixture();
    let initial = read(&api).await;
    let abort = |attempt| {
        api.mobile_account(AccountRequest::Abort {
            generation: initial.generation,
            attempt,
        })
    };
    let cancelled = abort(initial.attempt).await.unwrap();
    assert_eq!(cancelled.flow, AccountFlow::Idle);
    start(
        &api.state,
        initial.generation,
        initial.attempt,
        "",
        async |_| panic!("cancelled start reached transport"),
    )
    .await
    .unwrap();
    assert_eq!(read(&api).await.flow, AccountFlow::Idle);
    let waiting = begin(&api).await;
    assert_eq!(
        abort(initial.attempt).await.unwrap().flow,
        AccountFlow::Waiting
    );
    assert!(api.verification(waiting).is_some());
    assert_eq!(
        abort(cancelled.attempt).await.unwrap().flow,
        AccountFlow::Idle
    );
    assert!(api.verification(waiting).is_none());
    let fresh = login(&api, "bravo").await;
    let next = begin(&api).await;
    assert_eq!(
        abort(fresh.attempt).await.unwrap().flow,
        AccountFlow::Waiting
    );
    assert!(api.verification(next).is_some());
}

async fn no_poll(api: &OAuthFacade, revision: u64) {
    tick(
        &api.state,
        revision,
        async |_, _| panic!("duplicate transport"),
        async |_| panic!(),
    )
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn only_one_attempt_and_poll_even_during_reentry_and_slow_down() {
    let api = fixture();
    let state = &api.state;
    let r = read(&api).await;
    start(state, r.generation, r.attempt, "custom-123", async |id| {
        assert_eq!(id, "custom-123");
        let pending = read(&api).await;
        assert_eq!(pending.flow, AccountFlow::Starting);
        start(state, r.generation, pending.attempt, "", async |_| panic!())
            .await
            .unwrap();
        Ok(challenge())
    })
    .await
    .unwrap();
    let snapshot = read(&api).await;
    let rev = snapshot.attempt;
    let data = serde_json::to_string(&snapshot).unwrap();
    assert!(!data.contains("fixture-private"));
    assert!(!data.contains("device_code"));
    assert_eq!(
        api.verification(rev).unwrap(),
        ("DEMO-CODE".to_owned(), VERIFY.to_owned())
    );
    assert_eq!(snapshot.retry_ms, Some(5000));
    no_poll(&api, rev).await;
    advance(5).await;
    for inc in [Some(5), None, Some(5)] {
        let before = read(&api).await;
        tick(
            state,
            rev,
            async |id, code| {
                assert_eq!(id, "custom-123");
                assert_eq!(code, challenge().device_code);
                no_poll(&api, rev).await;
                Ok(DevicePollOutcome::Pending {
                    message: String::new(),
                    retry_after_increment_secs: inc,
                })
            },
            async |_| panic!(),
        )
        .await
        .unwrap();
        let ms = read(&api).await.retry_ms.unwrap();
        assert_eq!(before.attempt, rev);
        assert!(matches!(ms, 10000 | 15000));
        advance(ms / 1000 - 1).await;
        no_poll(&api, rev).await;
        advance(1).await;
    }
    advance(900).await;
    no_poll(&api, rev).await;
    let expired = read(&api).await;
    assert_eq!(expired.flow, AccountFlow::Expired);
    assert!(expired.user_code.is_none() && expired.retry_ms.is_none());
    assert!(api.verification(rev).is_none());
    assert!(begin(&api).await > rev);
}

#[tokio::test(start_paused = true)]
async fn transport_breaker_resets_then_stops_and_terminal_outcomes_retire_codes() {
    let api = fixture();
    let state = &api.state;
    let rev = begin(&api).await;
    for failure in (1..=9).chain(0..=10) {
        advance(5).await;
        tick(
            state,
            rev,
            async |_, _| {
                if failure == 0 {
                    Ok(oauth::classify_device_poll(
                        r#"{"error":"authorization_pending"}"#,
                    ))
                } else {
                    Err("fixture transport".into())
                }
            },
            async |_| panic!(),
        )
        .await
        .unwrap();
        let r = read(&api).await;
        if failure < 10 {
            assert_eq!(r.failures, failure);
            assert_eq!(r.flow, AccountFlow::Waiting);
        } else {
            assert_eq!(r.flow, AccountFlow::Network);
            assert_eq!(r.failures, 10);
            assert_eq!(r.retry_ms, Some(800_000));
            assert_eq!(r.user_code.as_deref(), Some("DEMO-CODE"));
            assert_eq!(r.verification_uri, Some(VERIFY));
            assert!(api.verification(rev).is_none());
            assert!(state.device_login.lock().unwrap().code.is_empty());
            advance(5).await;
            no_poll(&api, rev).await;
            assert_eq!(read(&api).await.retry_ms, Some(795_000));
        }
    }
    for (error, expected) in [
        ("access_denied", AccountFlow::Denied),
        ("expired_token", AccountFlow::Expired),
        ("bad", AccountFlow::Failed),
    ] {
        let rev = begin(&api).await;
        advance(5).await;
        tick(
            state,
            rev,
            async |_, _| {
                Ok(oauth::classify_device_poll(
                    &json!({"error":error}).to_string(),
                ))
            },
            async |_| panic!(),
        )
        .await
        .unwrap();
        let r = read(&api).await;
        assert_eq!(r.flow, expected);
        assert!(api.verification(rev).is_none());
        no_poll(&api, rev).await;
    }
}

#[tokio::test(start_paused = true)]
async fn stopped_code_expires_or_can_be_cancelled_while_start_failure_has_no_code() {
    let api = fixture();
    let initial = read(&api).await;
    start(
        &api.state,
        initial.generation,
        initial.attempt,
        "",
        async |_| Err("fixture transport".into()),
    )
    .await
    .unwrap();
    let failed = read(&api).await;
    assert_eq!(failed.flow, AccountFlow::Network);
    assert_eq!(failed.failures, 0);
    assert!(failed.user_code.is_none() && failed.verification_uri.is_none());
    assert!(failed.retry_ms.is_none());

    for cancel in [true, false] {
        let attempt = begin(&api).await;
        for _ in 0..10 {
            advance(5).await;
            tick(
                &api.state,
                attempt,
                async |_, _| Err("fixture transport".into()),
                async |_| panic!(),
            )
            .await
            .unwrap();
        }
        advance(849).await;
        no_poll(&api, attempt).await;
        let stopped = read(&api).await;
        assert_eq!(stopped.flow, AccountFlow::Network);
        assert_eq!(stopped.retry_ms, Some(1000));
        assert_eq!(stopped.user_code.as_deref(), Some("DEMO-CODE"));
        assert!(api.verification(attempt).is_none());
        if cancel {
            api.mobile_account(AccountRequest::Cancel { attempt })
                .await
                .unwrap();
        }
        advance(1).await;
        let end = read(&api).await;
        assert_eq!(
            end.flow,
            if cancel {
                AccountFlow::Idle
            } else {
                AccountFlow::Expired
            }
        );
        assert!(end.user_code.is_none() && end.verification_uri.is_none());
        assert!(end.retry_ms.is_none());
    }
}

#[test]
fn account_ipc_uses_snake_case_for_status_and_flow() {
    assert_eq!(json!(AccountStatus::SignedIn), "signed_in");
    assert_eq!(json!(AccountFlow::InvalidClient), "invalid_client");
    assert_eq!(json!(AccountFlow::Network), "network");
}

#[tokio::test(start_paused = true)]
async fn cancelled_start_profile_and_late_commit_cannot_replace_next_login_even_with_same_code() {
    let api = fixture();
    let state = &api.state;
    let cancel = |attempt| api.mobile_account(AccountRequest::Cancel { attempt });
    let r = read(&api).await;
    start(state, r.generation, r.attempt, "", async |_| {
        cancel(r.attempt + 1).await.unwrap();
        Ok(challenge())
    })
    .await
    .unwrap();
    assert_eq!(read(&api).await.flow, AccountFlow::Idle);
    let a = begin(&api).await;
    advance(5).await;
    tick(
        state,
        a,
        async |_, _| Ok(accepted()),
        async |_| {
            cancel(a).await.unwrap();
            let b = login(&api, "bravo").await;
            assert_ne!(a, b.attempt);
            Some(user("alpha"))
        },
    )
    .await
    .unwrap();
    assert_eq!(cancel(a).await.unwrap().user.unwrap().login, "bravo");
    let rev = begin(&api).await;
    advance(5).await;
    tick(
        state,
        rev,
        async |_, _| Ok(accepted()),
        async |_| {
            advance(901).await;
            Some(user("late"))
        },
    )
    .await
    .unwrap();
    let r = read(&api).await;
    assert_eq!(r.flow, AccountFlow::Expired);
    assert_eq!(r.user.unwrap().login, "bravo");
}

#[tokio::test(start_paused = true)]
async fn failed_storage_missing_profile_and_interrupted_process_are_distinct_without_any_native_bridge(
) {
    let api = fixture();
    let state = &api.state;
    let first = begin(&api).await;
    assert_eq!(
        state.db().unwrap().get_setting(PENDING).unwrap().as_deref(),
        Some("1")
    );
    assert!(
        !format!("{:?}", state.db().unwrap().get_all_settings().unwrap())
            .contains("fixture-private")
    );
    *state.device_login.lock().unwrap() = DeviceLogin::default();
    assert_eq!(read(&api).await.flow, AccountFlow::Interrupted);
    no_poll(&api, first).await;
    let rev = begin(&api).await;
    advance(5).await;
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    tick(
        state,
        rev,
        async |_, _| Ok(accepted()),
        async |_| Some(user("alpha")),
    )
    .await
    .unwrap();
    assert_eq!(read(&api).await.flow, AccountFlow::Storage);
    assert!(state.active_github_token().is_none());
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only=OFF")
        .unwrap();
    let r = login(&api, "alpha").await;
    state
        .db()
        .unwrap()
        .set_setting(oauth::SETTING_OAUTH_USER, "broken")
        .unwrap();
    let broken = read(&api).await;
    assert!(broken.user.is_none());
    assert_eq!(broken.status, AccountStatus::Unavailable);
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    assert!(api
        .mobile_account(AccountRequest::Logout {
            generation: r.generation
        })
        .await
        .is_err());
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only=OFF")
        .unwrap();
    let r = api
        .mobile_account(AccountRequest::Logout {
            generation: r.generation,
        })
        .await
        .unwrap();
    assert_eq!(r.status, AccountStatus::Anonymous);
    assert!(state.active_github_token().is_none());
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("DROP TABLE user_settings")
        .unwrap();
    assert!(api.mobile_account(AccountRequest::Read).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn offline_and_missing_scopes_keep_identity_but_logout_and_switch_retire_every_old_read() {
    let api = fixture();
    let state = &api.state;
    let a = login(&api, "alpha").await;
    refresh(state, a.generation, async |_| None).await.unwrap();
    let offline = read(&api).await;
    assert_eq!(offline.status, AccountStatus::Offline);
    assert_eq!(offline.user.unwrap().login, "alpha");
    for (list, org) in [(false, true), (true, false), (false, false)] {
        refresh(state, a.generation, async |_| {
            let mut u = user("alpha");
            u.has_list_scope = list;
            u.has_org_scope = org;
            Some((u, Some("data:fixture-avatar".into())))
        })
        .await
        .unwrap();
        let u = read(&api).await.user.unwrap();
        assert_eq!((u.has_list_scope, u.has_org_scope), (list, org));
    }
    {
        let db = state.db().unwrap();
        db.add_favorite("org/public", true).unwrap();
        db.save_starred_feed_cache("@me:alpha", "@me:alpha", "{}")
            .unwrap();
    }
    let old = state.social_request(false);
    refresh(state, a.generation, async |_| {
        login(&api, "bravo").await;
        Some((user("alpha"), None))
    })
    .await
    .unwrap();
    let b = api
        .mobile_account(AccountRequest::Logout {
            generation: a.generation,
        })
        .await
        .unwrap();
    assert_ne!(a.generation, b.generation);
    assert_eq!(b.user.as_ref().unwrap().login, "bravo");
    assert!(b.user.unwrap().avatar_url.is_empty());
    assert!(old.check(&state.db().unwrap()).is_err());
    assert!(state
        .db()
        .unwrap()
        .get_starred_feed_cache("@me:alpha")
        .unwrap()
        .is_none());
    refresh(state, b.generation, async |_| {
        api.mobile_account(AccountRequest::Logout {
            generation: b.generation,
        })
        .await
        .unwrap();
        Some((user("bravo"), None))
    })
    .await
    .unwrap();
    assert_eq!(read(&api).await.status, AccountStatus::Anonymous);
    assert_eq!(state.db().unwrap().get_favorites().unwrap(), ["org/public"]);
}

#[tokio::test]
async fn current_401_expires_once_and_late_401_cannot_revoke_even_a_reused_token() {
    use yezi_net::signals::AuthAttempt;
    let dir = tempfile::tempdir().unwrap();
    let rt = CoreRuntime::bootstrap_private(BootstrapOptions::isolated(dir.path())).unwrap();
    let api = rt.oauth();
    let state = &rt.state;
    let attempt = || {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::AUTHORIZATION,
            "Bearer fixture".parse().unwrap(),
        );
        AuthAttempt::for_headers(Some(&state.signals), &headers)
    };
    store_oauth_login(state, "fixture", Some(&user("alpha"))).unwrap();
    let old = attempt();
    store_oauth_login(state, "fixture", Some(&user("bravo"))).unwrap();
    old.check_401(401, "late");
    assert_eq!(read(&api).await.user.unwrap().login, "bravo");
    let mut events = EventRecorder::new(&rt.events);
    let current = attempt();
    current.check_401(401, "current");
    current.check_401(401, "repeat");
    tokio::time::timeout(Duration::from_secs(3), async {
        while read(&api).await.status != AccountStatus::Expired {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let r = read(&api).await;
    assert!(r.user.unwrap().is_expired);
    assert!(rt.shutdown().await);
    assert_eq!(
        events
            .drain()
            .iter()
            .filter(|ev| matches!(ev, CoreEvent::OAuthExpired))
            .count(),
        1
    );
    assert!(api.mobile_account(AccountRequest::Read).await.is_err());
}

#[tokio::test]
async fn only_public_client_ids_and_a_fixed_verification_origin_are_accepted() {
    let api = fixture();
    for id in [
        "bad value",
        "ghp_fixture",
        "github_pat_fixture",
        oauth::OAUTH_CLIENT_ID_PLACEHOLDER,
    ] {
        let r = read(&api).await;
        start(&api.state, r.generation, r.attempt, id, async |_| panic!())
            .await
            .unwrap();
        let r = read(&api).await;
        assert_eq!(r.flow, AccountFlow::InvalidClient);
        assert!(r.client_id.is_empty());
    }
    let mut code = challenge();
    code.verification_uri = "https://invalid.example/login/device".into();
    assert!(Challenge::new("client".into(), &code).is_none());
    assert!(serde_json::from_value::<AccountRequest>(
        json!({"action":"start","attempt":0,"generation":0,"client_id":"x"})
    )
    .is_err());
    assert!(serde_json::from_value::<AccountRequest>(
        json!({"action":"start","attempt":0,"generation":0,"clientId":"x"})
    )
    .is_ok());
    assert!(serde_json::from_value::<AccountRequest>(
        json!({"action":"poll","attempt":0,"deviceCode":"x"})
    )
    .is_err());
}

#[tokio::test(start_paused = true)]
async fn host_access_is_not_a_viewer_and_local_drafts_and_package_evidence_survive_logout() {
    let api = fixture();
    let state = &api.state;
    state.db().unwrap().conn().execute_batch(
        "INSERT INTO host_tokens(host, token, updated_at) VALUES ('github.com', 'fixture-host', 1);
         INSERT INTO custom_apps(id, payload_json, created_at, updated_at)
            VALUES ('sample/local', '{}', 1, 1);
         INSERT INTO apk_inventory(package_name, evidence) VALUES ('org.yezi.fixture', 'local');"
    ).unwrap();
    assert_eq!(read(&api).await.status, AccountStatus::Anonymous);
    let r = login(&api, "alpha").await;
    let r = api
        .mobile_account(AccountRequest::Logout {
            generation: r.generation,
        })
        .await
        .unwrap();
    assert_eq!(r.status, AccountStatus::Anonymous);
    assert!(r.user.is_none());
    assert!(!serde_json::to_string(&r).unwrap().contains("fixture-host"));
    assert_eq!(state.active_github_token().as_deref(), Some("fixture-host"));
    refresh(state, r.generation, async |_| {
        panic!("host token became a profile")
    })
    .await
    .unwrap();
    let db = state.db().unwrap();
    let rows: i64 = db.conn().query_row(
        "SELECT (SELECT COUNT(*) FROM custom_apps WHERE id='sample/local' AND status='draft')
              + (SELECT COUNT(*) FROM apk_inventory WHERE package_name='org.yezi.fixture' AND evidence='local')",
        [], |r| r.get(0)
    ).unwrap();
    assert_eq!(rows, 2);
}

#[tokio::test(start_paused = true)]
async fn delayed_scope_read_does_not_restore_permissions_after_a_newer_refresh() {
    let api = fixture();
    let state = &api.state;
    let r = login(&api, "alpha").await;
    refresh(state, r.generation, async |_| {
        refresh(state, r.generation, async |_| {
            let mut limited = user("alpha");
            limited.has_org_scope = false;
            Some((limited, None))
        })
        .await
        .unwrap();
        Some((user("alpha"), None))
    })
    .await
    .unwrap();
    assert!(!read(&api).await.user.unwrap().has_org_scope);
}

#[tokio::test(start_paused = true)]
async fn rejected_replacement_keeps_the_previous_account_and_reports_storage_failure() {
    let api = fixture();
    let state = &api.state;
    store_oauth_login(state, "fixture-original", Some(&user("alpha"))).unwrap();
    let original = read(&api).await;
    let request = state.social_request(false);
    {
        let db = state.db().unwrap();
        db.save_starred_feed_cache("@me:alpha", "@me:alpha", "{}")
            .unwrap();
        db.conn()
            .execute_batch(
                "CREATE TRIGGER reject_replacement BEFORE INSERT ON user_settings
                 WHEN NEW.key='github_oauth_user' AND NEW.value LIKE '%bravo%'
                 BEGIN SELECT RAISE(ABORT, 'blocked replacement'); END;",
            )
            .unwrap();
    }
    let revision = begin(&api).await;
    advance(5).await;
    tick(
        state,
        revision,
        async |_, _| Ok(accepted()),
        async |_| Some(user("bravo")),
    )
    .await
    .unwrap();

    let failed = read(&api).await;
    assert_eq!(failed.flow, AccountFlow::Storage);
    assert_eq!(failed.generation, original.generation);
    assert_eq!(failed.status, AccountStatus::SignedIn);
    assert_eq!(failed.user.unwrap().login, "alpha");
    assert_eq!(
        state.active_github_token().as_deref(),
        Some("fixture-original")
    );
    {
        let db = state.db().unwrap();
        request.check(&db).unwrap();
        assert_eq!(
            db.get_setting(oauth::SETTING_OAUTH_TOKEN)
                .unwrap()
                .as_deref(),
            Some("fixture-original")
        );
        assert!(db.get_starred_feed_cache("@me:alpha").unwrap().is_some());
        db.conn()
            .execute_batch("DROP TRIGGER reject_replacement")
            .unwrap();
    }
    let next = login(&api, "bravo").await;
    assert_ne!(next.generation, original.generation);
    assert_eq!(next.user.unwrap().login, "bravo");
    let db = state.db().unwrap();
    assert!(request.check(&db).is_err());
    assert!(db.get_starred_feed_cache("@me:alpha").unwrap().is_none());
}
