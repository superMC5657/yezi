// External fixture suite: requests below go through the actual detail resolver.
#[tokio::test]
async fn s33_detail_real_cancellation_and_scope_negatives() {
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    struct Fixture {
        base: String,
        control: String,
        client: reqwest::Client,
        endpoints: Value,
    }
    impl Fixture {
        fn from_env() -> Self {
            let f = std::env::var("YEZI_S33_FIXTURE").expect("endpoints.json");
            let f: Value = serde_json::from_slice(&std::fs::read(f).unwrap()).unwrap();
            Self {
                base: f["http"].as_str().unwrap().to_owned(),
                control: f["control"].as_str().unwrap().to_owned(),
                client: reqwest::Client::builder()
                    .no_proxy()
                    .timeout(Duration::from_secs(3))
                    .build()
                    .unwrap(),
                endpoints: f,
            }
        }
        async fn state(&self) -> Arc<crate::TestCatalogHost> {
            let host = test_state();
            s33_install_detail_transport(&host, &self.endpoints).await;
            Arc::new(host)
        }
        async fn post(&self, route: &str, body: Value) {
            self.client
                .post(format!("{}{route}", self.control))
                .json(&body)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
        }
        async fn plan(&self, label: &str, gates: Value, status: Value) {
            self.post(
                "/plan",
                json!({"label":label,"gates":gates,"status":status}),
            )
            .await;
        }
        async fn release(&self, gate: &str) {
            self.post(&format!("/release?gate={gate}"), json!({})).await;
        }
        async fn rows(&self) -> Vec<Value> {
            serde_json::from_str(
                &self
                    .client
                    .get(format!("{}/counts", self.control))
                    .send()
                    .await
                    .unwrap()
                    .error_for_status()
                    .unwrap()
                    .text()
                    .await
                    .unwrap(),
            )
            .unwrap()
        }
        async fn observe(&self, label: &str, path: &str, state: &str) {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if self
                    .rows()
                    .await
                    .iter()
                    .any(|r| r["label"] == label && r["route"] == path && r["state"] == state)
                {
                    return;
                }
                assert!(
                    Instant::now() < deadline,
                    "did not observe {label}/{path}/{state}: {:?}",
                    self.rows().await
                );
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        }
        fn start(
            &self,
            state: Arc<crate::TestCatalogHost>,
            force: bool,
        ) -> tokio::task::JoinHandle<crate::AppResult<AppDetail>> {
            let base = self.base.clone();
            tokio::spawn(async move {
                state
                    .signals
                    .scope(resolve_app_detail(
                        state.as_ref(),
                        github(&base),
                        "acme/tool",
                        force,
                    ))
                    .await
            })
        }
    }
    async fn result(
        task: tokio::task::JoinHandle<crate::AppResult<AppDetail>>,
    ) -> crate::AppResult<AppDetail> {
        tokio::time::timeout(Duration::from_secs(6), task)
            .await
            .expect("caller stranded")
            .expect("caller panicked")
    }
    fn login(state: &crate::TestCatalogHost, token: &str) {
        let db = state.db().unwrap();
        crate::oauth::save_oauth_session(&db, token, None);
        state.signals.replace_oauth_session(Some(token));
        *state.github_token.lock().unwrap() = Some(token.into());
    }
    fn logout(state: &crate::TestCatalogHost) {
        let db = state.db().unwrap();
        crate::oauth::revoke_oauth_session(
            &db,
            &state.github_token,
            crate::oauth::RevokeReason::ManualLogout,
        )
        .unwrap();
        state.signals.replace_oauth_session(None);
    }
    fn verify_published(state: &crate::TestCatalogHost, marker: &str) {
        let db = state.db().unwrap();
        let saved = db.get_app_detail("acme/tool", None).unwrap().unwrap();
        assert_eq!(saved.core.latest_version, format!("v1.0.0-{marker}"));
        assert_eq!(
            db.get_etag("https://api.github.com/repos/acme/tool/releases/latest")
                .unwrap()
                .as_deref(),
            Some(format!("\"fixture-{marker}-release\"").as_str())
        );
        assert!(saved.readme_markdown.contains(marker));
    }

    let f = Fixture::from_env();
    // A survivor is attached before owner abort. Its replacement performs exactly one fresh wave.
    let state = f.state().await;
    f.plan("first", json!([["release", "none", "first"]]), json!({}))
        .await;
    let owner = f.start(state.clone(), true);
    f.observe("first", "release", "received").await;
    let peer = resolve_app_detail(state.as_ref(), github(&f.base), "ACME/Tool", true);
    tokio::pin!(peer);
    assert!(futures_util::poll!(&mut peer).is_pending());
    f.plan("survivor", json!([]), json!({})).await;
    owner.abort();
    assert!(owner.await.unwrap_err().is_cancelled());
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(6), peer)
            .await
            .unwrap()
            .unwrap()
            .core
            .latest_version,
        "v1.0.0-survivor"
    );
    f.observe("first", "release", "cancelled-before-reply")
        .await;
    assert_eq!(
        f.rows()
            .await
            .iter()
            .filter(
                |r| r["route"] == "release" && (r["label"] == "first" || r["label"] == "survivor")
            )
            .count(),
        2
    );
    verify_published(&state, "survivor");

    let state = f.state().await;
    f.plan("last", json!([["release", "none", "last"]]), json!({}))
        .await;
    let last = f.start(state.clone(), true);
    f.observe("last", "release", "received").await;
    last.abort();
    assert!(last.await.unwrap_err().is_cancelled());
    f.observe("last", "release", "cancelled-before-reply").await;
    assert!(state
        .db()
        .unwrap()
        .get_app_detail("acme/tool", None)
        .unwrap()
        .is_none());
    f.plan("replacement", json!([]), json!({})).await;
    assert_eq!(
        result(f.start(state.clone(), true))
            .await
            .unwrap()
            .core
            .latest_version,
        "v1.0.0-replacement"
    );
    verify_published(&state, "replacement");

    // Same canonical key with separate SQLite instances: B completes while A is still gated.
    let left = f.state().await;
    let right = f.state().await;
    f.plan(
        "isolateda",
        json!([["release", "none", "isolateda"]]),
        json!({}),
    )
    .await;
    let a = f.start(left.clone(), true);
    f.observe("isolateda", "release", "received").await;
    f.plan("isolatedb", json!([]), json!({})).await;
    assert_eq!(
        result(f.start(right.clone(), true))
            .await
            .unwrap()
            .core
            .latest_version,
        "v1.0.0-isolatedb"
    );
    assert!(!a.is_finished());
    // A's README is fetched after its release completes, so restore its upstream data plan.
    f.plan("isolateda", json!([]), json!({})).await;
    f.release("isolateda").await;
    assert_eq!(
        result(a).await.unwrap().core.latest_version,
        "v1.0.0-isolateda"
    );
    verify_published(&left, "isolateda");
    verify_published(&right, "isolatedb");

    // Account transition cases, using the same CatalogHost, DB, coordinates and API.
    for (old, new, token_a, token_b, auth, code) in [
        ("oldok", "newok", "fixture-a", "fixture-b", "A", 200),
        ("old401", "new401", "fixture-a", "fixture-b", "A", 401),
        (
            "sameold",
            "samenew",
            "fixture-shared",
            "fixture-shared",
            "same",
            200,
        ),
    ] {
        let mut fixture_state = test_state();
        let (quota_tx, _quota_rx) = tokio::sync::mpsc::unbounded_channel();
        let (auth_tx, mut auth_rx) = tokio::sync::mpsc::unbounded_channel();
        fixture_state.signals =
            crate::RuntimeSignals::with_channels(std::sync::Arc::default(), quota_tx, auth_tx);
        s33_install_detail_transport(&fixture_state, &f.endpoints).await;
        let state = Arc::new(fixture_state);
        login(&state, token_a);
        f.plan(
            old,
            json!([["release", auth, old]]),
            json!({"release":code}),
        )
        .await;
        let a = f.start(state.clone(), true);
        f.observe(old, "release", "received").await;
        logout(&state);
        login(&state, token_b);
        f.plan(new, json!([]), json!({})).await;
        assert_eq!(
            result(f.start(state.clone(), true))
                .await
                .unwrap()
                .core
                .latest_version,
            format!("v1.0.0-{new}")
        );
        assert!(!a.is_finished());
        f.release(old).await;
        assert!(
            result(a).await.is_err(),
            "superseded {old} leaked a success"
        );
        f.observe(old, "release", &format!("completed-{code}"))
            .await;
        assert_eq!(state.github_token.lock().unwrap().as_deref(), Some(token_b));
        verify_published(&state, new);
        assert!(
            auth_rx.try_recv().is_err(),
            "old credentials requested revocation"
        );
        if code == 401 {
            f.plan("active401", json!([]), json!({"release":401})).await;
            let _ = result(f.start(state.clone(), true)).await;
            f.observe("active401", "release", "completed-401").await;
            let notice = tokio::time::timeout(Duration::from_secs(2), auth_rx.recv())
                .await
                .expect("active 401 was not reported")
                .expect("closed auth channel");
            assert_eq!(notice, state.signals.auth_generation());
        }
    }

    // Ordinary cold validation may share no result with a simultaneously forced refresh.
    let state = f.state().await;
    f.plan(
        "oldmode",
        json!([["release", "none", "oldmode"]]),
        json!({}),
    )
    .await;
    let old = f.start(state.clone(), false);
    f.observe("oldmode", "release", "received").await;
    f.plan("force", json!([]), json!({})).await;
    assert_eq!(
        result(f.start(state.clone(), true))
            .await
            .unwrap()
            .core
            .latest_version,
        "v1.0.0-force"
    );
    assert!(!old.is_finished());
    f.release("oldmode").await;
    let _ = result(old).await;
    verify_published(&state, "force");
    println!("S33_NEGATIVES=leader takeover; last TCP EOF; replacement; instance isolation; late200; late401; same-string relogin; force");
}
