// Prepared only; include verbatim in repositories/detail_service_tests.rs in the private
// red/green sources after sign-off. This test uses the real resolve_app_detail entry.
// Make all actual network branches deterministic: GitHub API, SimpleIcons and
// Git tree probes (404 on this fixture). No broad TLS trust or DNS override.
async fn s33_install_detail_transport(state: &crate::TestCatalogHost, fixture: &serde_json::Value) {
    use yezi_net::client_registry::{current, PoolKind};
    let addr = std::net::SocketAddr::from((
        [127, 0, 0, 1],
        fixture["tls_port"].as_u64().unwrap().try_into().unwrap(),
    ));
    let ca = std::fs::read(fixture["ca"].as_str().unwrap()).unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve("api.github.com", addr)
        .resolve("github.com", addr)
        .resolve("cdn.simpleicons.org", addr)
        .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    state
        .signals
        .scope(async {
            let snap = crate::proxy::current_proxy_snapshot();
            current().install_s33_test_fixture(PoolKind::Api, &snap, &[], client.clone());
            current().install_s33_test_fixture(PoolKind::IconCdn, &snap, &[], client);
        })
        .await;
}

#[tokio::test]
async fn s33_detail_blackbox_five_force_callers_count_the_full_fanout() {
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    async fn rows(client: &reqwest::Client, control: &str, marker: &str) -> Vec<Value> {
        let body = client
            .get(format!("{control}/counts"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .text()
            .await
            .unwrap();
        serde_json::from_str::<Vec<Value>>(&body)
            .unwrap()
            .into_iter()
            .filter(|row| row["label"].as_str() == Some(marker))
            .collect()
    }

    async fn post(client: &reqwest::Client, path: String, value: Value) {
        client
            .post(path)
            .json(&value)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }

    fn fanout(rows: &[Value]) -> std::collections::BTreeMap<String, usize> {
        let mut counts = std::collections::BTreeMap::new();
        for row in rows {
            let path = row["path"].as_str().expect("upstream path");
            assert_eq!(row["auth"], "none");
            let method = row["method"].as_str().expect("upstream method");
            *counts.entry(format!("{method} {path}")).or_default() += 1;
        }
        counts
    }

    let fixture = std::env::var("YEZI_S33_FIXTURE").expect("local fixture endpoints.json");
    let fixture: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    let base = fixture["http"].as_str().unwrap();
    let control = fixture["control"].as_str().unwrap();
    let want_shared = match std::env::var("YEZI_S33_EXPECT").unwrap().as_str() {
        "baseline" => false,
        "candidate" => true,
        _ => panic!("choose baseline or candidate"),
    };
    let sidecar = reqwest::ClientBuilder::new()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    post(&sidecar, format!("{control}/plan"), json!({"label":"one"})).await;
    let single_state = test_state();
    s33_install_detail_transport(&single_state, &fixture).await;
    let single = single_state
        .signals
        .scope(resolve_app_detail(
            &single_state,
            github(base),
            "acme/tool",
            true,
        ))
        .await
        .unwrap();
    assert_eq!(single.core.latest_version, "v1.0.0-one");
    let one = fanout(&rows(&sidecar, control, "one").await);
    let release_path = "GET /repos/acme/tool/releases/latest";
    assert_eq!(one.get(release_path), Some(&1));

    post(
        &sidecar,
        format!("{control}/plan"),
        json!({"label":"wave","gates":[["release","none","wave"]]}),
    )
    .await;
    let shared_state = Arc::new(test_state());
    s33_install_detail_transport(shared_state.as_ref(), &fixture).await;
    let ready = Arc::new(tokio::sync::Barrier::new(6));
    let (polled_tx, mut polled_rx) = tokio::sync::mpsc::channel(5);
    let participants = (0..5)
        .map(|_| {
            let ready = Arc::clone(&ready);
            let state = Arc::clone(&shared_state);
            let base = base.to_owned();
            let polled = polled_tx.clone();
            tokio::spawn(async move {
                ready.wait().await;
                let request = state.signals.scope(resolve_app_detail(
                    state.as_ref(),
                    github(&base),
                    "acme/tool",
                    true,
                ));
                tokio::pin!(request);
                assert!(futures_util::poll!(&mut request).is_pending());
                polled.send(()).await.unwrap();
                request.await
            })
        })
        .collect::<Vec<_>>();
    ready.wait().await;
    for _ in 0..5 {
        tokio::time::timeout(Duration::from_secs(3), polled_rx.recv())
            .await
            .expect("caller never polled")
            .expect("caller dropped");
    }

    let expect_before_unblock = if want_shared { 1 } else { 5 };
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let count = rows(&sidecar, control, "wave")
            .await
            .iter()
            .filter(|row| row["route"] == "release")
            .count();
        if count >= expect_before_unblock {
            break;
        }
        assert!(
            Instant::now() <= deadline,
            "release traffic before opening the fixture gate: {count}, expected at least {expect_before_unblock}",
        );
        tokio::time::sleep(Duration::from_millis(12)).await;
    }
    post(&sidecar, format!("{control}/release?gate=wave"), json!({})).await;

    for participant in participants {
        let result = tokio::time::timeout(Duration::from_secs(6), participant)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(result.core.latest_version, "v1.0.0-wave");
    }
    let observed = fanout(&rows(&sidecar, control, "wave").await);
    if want_shared {
        assert_eq!(
            observed, one,
            "all endpoint counts must equal one full load"
        );
    } else {
        assert_eq!(
            observed,
            one.iter()
                .map(|(path, count)| (path.clone(), count * 5))
                .collect(),
            "baseline did not reproduce all five separated upstream waves"
        );
        assert!(
            observed.contains_key("HEAD /tool"),
            "actual CDN probe should reach the fixture"
        );
    }
    println!(
        "S33_DETAIL={}",
        json!({"one":one,"five":observed,"candidate":want_shared})
    );
}
