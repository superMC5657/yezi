// Prepared only. Include in trends/tests.rs in a clean, private red/green source.
#[tokio::test]
async fn s33_daily_blackbox_five_force_callers_at_the_real_transport() {
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use yezi_net::client_registry::{current, PoolKind};

    let fixture: Value =
        serde_json::from_slice(&std::fs::read(std::env::var("YEZI_S33_FIXTURE").unwrap()).unwrap())
            .unwrap();
    let control = fixture["control"].as_str().unwrap();
    let mark = "daily-wave";
    let expected = match std::env::var("YEZI_S33_EXPECT").unwrap().as_str() {
        "baseline" => 5,
        "candidate" => 1,
        _ => panic!("choose baseline or candidate"),
    };

    let sidecar = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap();
    let rows = || async {
        sidecar
            .get(format!("{control}/counts"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Vec<Value>>()
            .await
            .unwrap()
            .into_iter()
            .filter(|row| row["label"].as_str() == Some(mark))
            .collect::<Vec<_>>()
    };
    sidecar
        .post(format!("{control}/plan"))
        .json(&json!({"label":mark,"gates":[["trend","none","wave"]]}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    let state = Arc::new(crate::TestCatalogHost::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    ));
    let actual_socket = std::net::SocketAddr::from((
        [127, 0, 0, 1],
        fixture["tls_port"].as_u64().unwrap().try_into().unwrap(),
    ));
    let ca = std::fs::read(fixture["ca"].as_str().unwrap()).unwrap();
    let ct = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve("github.com", actual_socket)
        .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap();
    state
        .signals
        .scope(async {
            // The real Daily path uses the runtime's Api pool and normal HTTPS allowlist.
            // The installer already uses this shape of test fixture for its Download pool.
            let snap = crate::proxy::current_proxy_snapshot();
            current().install_s33_test_fixture(PoolKind::Api, &snap, &[], ct);
        })
        .await;

    let ready = Arc::new(tokio::sync::Barrier::new(6));
    let (started_tx, mut started_rx) = tokio::sync::mpsc::channel(5);
    let callers = (0..5)
        .map(|_| {
            let state = state.clone();
            let ready = ready.clone();
            let started = started_tx.clone();
            tokio::spawn(async move {
                ready.wait().await;
                state
                    .signals
                    .scope(async {
                        let query =
                            super::get_trend_board(state.as_ref(), "daily", None, None, true);
                        tokio::pin!(query);
                        assert!(futures_util::poll!(&mut query).is_pending());
                        started.send(()).await.unwrap();
                        query.await
                    })
                    .await
            })
        })
        .collect::<Vec<_>>();
    ready.wait().await;
    for _ in 0..5 {
        tokio::time::timeout(Duration::from_secs(3), started_rx.recv())
            .await
            .unwrap()
            .unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if rows().await.len() >= expected {
            break;
        }
        assert!(
            Instant::now() <= deadline,
            "Daily upstream did not reach its response gate"
        );
        tokio::time::sleep(Duration::from_millis(12)).await;
    }
    sidecar
        .post(format!("{control}/release?gate=wave"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    for caller in callers {
        let board = tokio::time::timeout(Duration::from_secs(6), caller)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(!board.stale);
        assert_eq!(board.repos.len(), 1);
        assert_eq!(board.repos[0].id, "acme/tool");
    }
    let captured = rows().await;
    assert_eq!(captured.len(), expected);
    assert!(captured.iter().all(|row| row["route"] == "trend"
        && row["query"] == "since=daily"
        && row["tls"] == true
        && row["auth"] == "none"));
    println!(
        "S33_DAILY={}",
        json!({"requests":captured.len(),"five_results":true,"tls":true})
    );
}
