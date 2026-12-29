use super::*;
#[cfg(all(windows, target_arch = "x86_64"))]
mod install;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Server {
    listener: TcpListener,
    source: String,
}

impl Server {
    async fn start(market: &mut Market) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let source = format!("http://{}/index.json", listener.local_addr().unwrap());
        market.doc["source"] = json!(source);
        let now = yezi_model::now_secs();
        market.doc["issued"] = json!(now);
        market.doc["expires"] = json!(now + 3600);
        Self { listener, source }
    }
    fn open(&self, market: &Market, channel: &str) -> Plugins {
        self.service(market, channel, Arc::new(Fake))
    }

    fn service(&self, market: &Market, channel: &str, provider: Arc<dyn Provider>) -> Plugins {
        let policy = Policy::default()
            .isolated_market(
                &self.source,
                &public(&market.root),
                &public(&market.official),
            )
            .unwrap();
        Plugins::new(
            market.dir.path().join("client"),
            channel,
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
            policy,
            provider,
            Arc::new(Fake),
        )
    }
    async fn receive(&self, path: &str, tag: Option<&str>) -> tokio::net::TcpStream {
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(4), self.listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut data = vec![];
        while !data.ends_with(b"\r\n\r\n") {
            assert!(data.len() < 8192);
            data.push(stream.read_u8().await.unwrap());
        }
        let request = String::from_utf8(data).unwrap().to_ascii_lowercase();
        assert_eq!(
            request.lines().next().unwrap(),
            format!("get {path} http/1.1")
        );
        assert!(
            !request.contains("authorization:")
                && !request.contains("cookie:")
                && !request.contains("referer:")
        );
        assert_eq!(
            request
                .lines()
                .find_map(|l| l.strip_prefix("if-none-match: ")),
            tag
        );
        stream
    }
    async fn refresh(
        &self,
        s: &Plugins,
        tag: Option<&str>,
        status: &str,
        headers: &str,
        body: &[u8],
    ) -> Result<Reply> {
        let (result, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
            let mut stream = self.receive("/index.json", tag).await;
            respond(&mut stream, status, headers, body).await;
        });
        result
    }
}
async fn respond(stream: &mut tokio::net::TcpStream, status: &str, headers: &str, body: &[u8]) {
    stream
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let _ = stream.write_all(body).await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn refresh_is_explicit_anonymous_and_never_installs_or_starts_a_runtime() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    assert_eq!(s.snapshot().market.state, MarketState::Idle);
    assert_eq!(s.snapshot().discovery.len(), 2);
    server
        .refresh(&s, None, "200 OK", "ETag: \"s1\"\r\n", &market.signed())
        .await
        .unwrap();
    let snapshot = s.snapshot();
    assert_eq!(snapshot.market.state, MarketState::Verified);
    assert_eq!(snapshot.market.sequence, Some(1));
    assert_eq!(snapshot.discovery.len(), 3);
    assert!(snapshot.plugins.is_empty() && snapshot.runtime.pid.is_none());
    assert_eq!(snapshot.runtime.state, RuntimeState::Missing);
    let Reply::Snapshot(found) = s
        .dispatch(Action::Discover {
            query: "  eXaMPLe   Echo ".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(found.discovery.len(), 1);
    assert_eq!(found.discovery[0].package.source, Source::Market);
    assert_eq!(found.discovery[0].action, OfferAction::Install);
    drop(s);
    let s = server.open(&market, "stable");
    assert_eq!(s.snapshot().market.state, MarketState::Cached);
    assert_eq!(s.snapshot().discovery.len(), 3);
    server
        .refresh(
            &s,
            Some("\"s1\""),
            "304 Not Modified",
            "ETag: \"s1\"\r\n",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(s.snapshot().market.state, MarketState::Verified);
}

async fn sync(server: &Server, s: &Plugins, market: &Market) {
    server
        .refresh(s, None, "200 OK", "", &market.signed())
        .await
        .unwrap();
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn invalid_responses_and_unconditional_304_never_promote_or_extend_a_snapshot() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    assert!(server
        .refresh(&s, None, "304 Not Modified", "ETag: \"s1\"\r\n", &[])
        .await
        .is_err());
    assert_eq!(s.snapshot().market.state, MarketState::Offline);
    assert_eq!(s.snapshot().discovery.len(), 2);
    server
        .refresh(&s, None, "200 OK", "ETag: \"s1\"\r\n", &market.signed())
        .await
        .unwrap();
    let good = s.snapshot().market;
    market.doc["sequence"] = json!(2);
    let forged = envelope(&market.author, &market.doc);
    for (status, headers, bytes) in [
        ("304 Not Modified", "ETag: \"other\"\r\n", vec![]),
        ("304 Not Modified", "", vec![]),
        (
            "302 Found",
            "Location: http://127.0.0.1:1/index.json\r\n",
            vec![],
        ),
        ("206 Partial Content", "", market.signed()),
        ("200 OK", "", forged),
        (
            "200 OK",
            "",
            vec![0; Policy::default().market.index_bytes + 1],
        ),
    ] {
        assert!(
            server
                .refresh(&s, Some("\"s1\""), status, headers, &bytes)
                .await
                .is_err(),
            "{status}"
        );
        let snapshot = s.snapshot();
        assert_eq!(snapshot.market.verified_at, good.verified_at);
        assert_eq!(snapshot.market.sequence, good.sequence);
        assert_eq!(snapshot.market.state, MarketState::Offline);
        assert_eq!(snapshot.discovery.len(), 3);
        assert_eq!(
            snapshot.discovery.last().unwrap().action,
            OfferAction::Conflict
        );
    }
}

#[tokio::test]
async fn newer_verified_results_survive_late_responses_restart_and_old_snapshot_replacement() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "preview");
    let old = market.signed();
    sync(&server, &s, &market).await;
    let directory = market.dir.path().join("client/plugins/preview/market");
    let path = fs::read_dir(&directory)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let original = fs::read(&path).unwrap();
    market.doc["sequence"] = json!(2);
    let (late, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
        let mut slow = server.receive("/index.json", None).await;
        sync(&server, &s, &market).await;
        respond(&mut slow, "200 OK", "", &old).await;
    });
    assert!(late.is_err());
    assert_eq!(s.snapshot().market.sequence, Some(2));
    assert_eq!(s.snapshot().market.state, MarketState::Verified);
    drop(s);
    let s = server.open(&market, "preview");
    assert!(matches!(
        server.refresh(&s, None, "200 OK", "", &old).await,
        Err(Error::History)
    ));
    assert_eq!(s.snapshot().market.sequence, Some(2));
    drop(s);
    fs::write(&path, &original).unwrap();
    let broken = server.open(&market, "preview");
    assert_eq!(broken.snapshot().market.state, MarketState::History);
    assert!(matches!(
        broken.dispatch(Action::RefreshMarket).await,
        Err(Error::History)
    ));
    assert!(broken
        .snapshot()
        .discovery
        .iter()
        .all(|o| o.action == OfferAction::Conflict));
    drop(broken);
    fs::remove_file(&path).unwrap();
    assert_eq!(
        server.open(&market, "preview").snapshot().market.state,
        MarketState::History
    );
}

#[tokio::test]
async fn concurrent_304_cannot_apply_a_previous_condition_to_a_new_sequence() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(compare());
    let s = server.open(&market, "stable");
    server
        .refresh(&s, None, "200 OK", "ETag: \"same\"\r\n", &market.signed())
        .await
        .unwrap();
    market.doc["sequence"] = json!(2);
    let (result, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
        let mut fast = server.receive("/index.json", Some("\"same\"")).await;
        let (second, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
            let mut slow = server.receive("/index.json", Some("\"same\"")).await;
            respond(&mut fast, "200 OK", "ETag: \"same\"\r\n", &market.signed()).await;
            while s.snapshot().market.sequence != Some(2) {
                tokio::task::yield_now().await;
            }
            respond(&mut slow, "304 Not Modified", "ETag: \"same\"\r\n", &[]).await;
        });
        assert!(matches!(second, Err(Error::Stale)));
    });
    result.unwrap();
    assert_eq!(s.snapshot().market.state, MarketState::Verified);
    assert_eq!(s.snapshot().market.sequence, Some(2));
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn publish_official(market: &mut Market, version: &str) {
    let mut next = market.doc["packages"][0]["record"]["manifest"].clone();
    next["version"] = json!(version);
    std::mem::swap(&mut market.author, &mut market.official);
    market.publish(next);
    std::mem::swap(&mut market.author, &mut market.official);
    market.doc["packages"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["record"]["official"] = json!(true);
}

fn offer(s: &Plugins, id: &str) -> Offer {
    s.snapshot()
        .discovery
        .into_iter()
        .find(|item| item.package.manifest.id == id)
        .unwrap()
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn same_digest_prefers_bundled_and_offline_falls_back_without_downgrading() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    let s = server.open(&market, "stable");
    let id = "dev.yezi.translate";
    sync(&server, &s, &market).await;
    assert_eq!(offer(&s, id).package.source, Source::Bundled);
    assert_eq!(s.snapshot().discovery.len(), 2);
    market.doc["sequence"] = json!(2);
    publish_official(&mut market, "1.1.0");
    sync(&server, &s, &market).await;
    assert_eq!(offer(&s, id).package.source, Source::Market);
    assert_eq!(s.snapshot().discovery.len(), 2);
    assert!(s.snapshot().market.publications[id].official);
    assert!(server.refresh(&s, None, "503 Down", "", &[]).await.is_err());
    assert_eq!(offer(&s, id).package.source, Source::Bundled);
    assert_eq!(offer(&s, id).action, OfferAction::Install);
    assert_eq!(server.open(&market, "stable").snapshot().discovery.len(), 2);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn highest_compatible_eligible_version_respects_channel_even_when_newer_versions_exist() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    for version in ["1.1.0-beta.1", "1.0.0", "2.0.0"] {
        let mut v = compare();
        v["version"] = json!(version);
        if version == "2.0.0" {
            v["requires"] = json!(["catalog.selection", "result.table", "personal.read"]);
        }
        market.publish(v);
    }
    for (channel, version) in [("stable", "1.0.0"), ("preview", "1.1.0-beta.1")] {
        let s = server.open(&market, channel);
        sync(&server, &s, &market).await;
        assert_eq!(s.snapshot().discovery.len(), 3);
        let notice = json!(s.snapshot().market)["notices"]["example.compare"].clone();
        assert_eq!(notice["target"], "windows-x86_64");
        assert_eq!(notice["app"], ">=0.4.2, <1.0.0");
        assert_eq!(notice["requires"][2], "personal.read");
        let selected = offer(&s, "example.compare");
        assert_eq!(selected.package.manifest.version, version);
        assert_eq!(selected.action, OfferAction::Install);
        assert_eq!(
            s.snapshot().market.notices["example.compare"].reason,
            Error::UnsupportedCapability
        );
    }
}

#[tokio::test]
async fn history_invalidated_while_running_cannot_be_silently_overwritten() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let path = market.dir.path().join("client/plugins/stable/market.guard");
    fs::write(&path, b"corrupt").unwrap();
    market.doc["sequence"] = json!(2);
    assert!(matches!(
        server
            .refresh(&s, None, "200 OK", "", &market.signed())
            .await,
        Err(Error::History)
    ));
    assert_eq!(s.snapshot().market.state, MarketState::History);
    assert_eq!(fs::read(&path).unwrap(), b"corrupt");
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn signed_expiration_is_not_extended_by_a_late_304_or_restart() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    publish_official(&mut market, "1.2.0");
    let s = server.open(&market, "stable");
    let expires = yezi_model::now_secs() + 2;
    market.doc["expires"] = json!(expires);
    server
        .refresh(&s, None, "200 OK", "ETag: \"v\"\r\n", &market.signed())
        .await
        .unwrap();
    let at = s.snapshot().market.verified_at;
    let (result, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
        let mut old = server.receive("/index.json", Some("\"v\"")).await;
        while yezi_model::now_secs() < expires {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        respond(&mut old, "304 Not Modified", "ETag: \"v\"\r\n", &[]).await;
    });
    assert!(result.is_err());
    for service in [s, server.open(&market, "stable")] {
        let snapshot = service.snapshot();
        assert_eq!(snapshot.market.verified_at, at);
        assert_eq!(snapshot.market.state, MarketState::Expired);
        assert_eq!(
            offer(&service, "dev.yezi.translate").package.source,
            Source::Bundled
        );
        assert!(server
            .refresh(&service, None, "304 Not Modified", "ETag: \"v\"\r\n", &[])
            .await
            .is_err());
    }
}

#[tokio::test]
async fn unconfigured_clients_stay_offline_and_an_invalid_official_identity_cannot_hide_the_bundled_offer(
) {
    let mut market = Market::new();
    let plain = Plugins::new(
        market.dir.path().to_owned(),
        "stable",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake),
    );
    assert_eq!(plain.snapshot().market.state, MarketState::Unconfigured);
    assert!(plain.snapshot().market.error.is_none());
    assert_eq!(plain.snapshot().discovery.len(), 2);
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    let item = &mut market.doc["packages"][0];
    let raw = item["record"]["manifest"].clone();
    let mut imitation = release(&market.official, &raw, &zip(&raw.to_string()));
    imitation["published"] = json!(1);
    imitation["record"]["official"] = json!(true);
    *item = imitation;
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let id = "dev.yezi.translate";
    assert_eq!(s.snapshot().market.notices[id].reason, Error::Identity);
    assert_eq!(offer(&s, id).package.source, Source::Bundled);
    assert_eq!(offer(&s, id).action, OfferAction::Install);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn blocked_offers_explain_api_platform_review_and_client_limitations_separately() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let reasons = [
        Error::UnsupportedApi,
        Error::Unsupported,
        Error::Unreviewed,
        Error::Incompatible,
        Error::UnsupportedCapability,
    ];
    for i in 0..reasons.len() {
        let mut m = compare();
        m["id"] = json!(format!("example.case{i}"));
        if i == 0 {
            m["api"] = json!(3);
        }
        if i == 4 {
            m["requires"] = json!(["asset.write"]);
        }
        market.publish(m);
    }
    market.doc["packages"][1]["target"] = json!("linux-x86_64");
    market.doc["packages"][2]["reviewed"] = json!(false);
    market.doc["packages"][3]["app"] = json!(">=9999.0.0");
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    assert_eq!(s.snapshot().discovery.len(), 2);
    for (i, reason) in reasons.into_iter().enumerate() {
        assert_eq!(
            s.snapshot().market.notices[&format!("example.case{i}")].reason,
            reason
        );
    }
}

#[tokio::test]
async fn searching_installed_plugins_does_not_hide_the_full_registry_from_other_views() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let s = server.open(&market, "preview");
    for id in ["first", "second"] {
        let path = market.dir.path().join(format!("{id}.zip"));
        fs::write(
            &path,
            zip(&VALID.replace("example.echo", &format!("example.{id}"))),
        )
        .unwrap();
        install(&s, &path, true).await;
    }
    let Reply::Snapshot(data) = s
        .dispatch(Action::Discover {
            query: "  SECOND  content.readme ".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(data.plugins.len(), 1);
    assert!(data.plugins.contains_key("example.second"));
    assert_eq!(s.snapshot().plugins.len(), 2);
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
#[tokio::test]
async fn a_reviewed_windows_archive_does_not_authorize_a_different_platform() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let snapshot = s.snapshot();
    assert_eq!(snapshot.market.state, MarketState::Verified);
    assert_eq!(
        snapshot.market.notices["example.echo"].reason,
        Error::Unsupported
    );
    assert!(snapshot
        .discovery
        .iter()
        .all(|o| o.package.source == Source::Bundled));
    assert!(matches!(
        s.dispatch(Action::Download {
            id: "example.echo".into(),
            digest: market.doc["packages"][0]["record"]["sha256"]
                .as_str()
                .unwrap()
                .into(),
            request: "unsupported".into()
        })
        .await,
        Err(Error::Unsupported)
    ));
}

#[tokio::test]
async fn a_full_identical_index_can_be_reverified_without_an_etag_but_not_replaced_at_equal_sequence(
) {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let original = s.snapshot().market;
    sync(&server, &s, &market).await;
    drop(s);
    let s = server.open(&market, "stable");
    assert_eq!(s.snapshot().market.state, MarketState::Cached);
    sync(&server, &s, &market).await;
    let after = s.snapshot().market;
    assert_eq!(after.state, MarketState::Verified);
    assert_eq!(after.sequence, original.sequence);
    assert_eq!(after.expires_at, original.expires_at);
    let previous = market.signed();
    market.doc["packages"][0]["listed"] = json!(false);
    assert!(matches!(
        server
            .refresh(&s, None, "200 OK", "", &market.signed())
            .await,
        Err(Error::History)
    ));
    assert_eq!(s.snapshot().market.verified_at, after.verified_at);
    let (late, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
        let mut delayed = server.receive("/index.json", None).await;
        assert!(server.refresh(&s, None, "503 Down", "", &[]).await.is_err());
        respond(&mut delayed, "200 OK", "", &previous).await;
    });
    assert!(matches!(late, Err(Error::Stale)));
    assert_eq!(s.snapshot().market.state, MarketState::Offline);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn a_revoked_bundled_offer_cannot_hide_a_compatible_release_for_a_new_install() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    publish_official(&mut market, "0.9.0");
    let id = "dev.yezi.translate";
    let s = server.open(&market, "stable");
    market.doc["revocations"] = json!([{"scope":"version","id":id,"version":"1.0.0"}]);
    sync(&server, &s, &market).await;
    let item = offer(&s, id);
    assert_eq!(item.package.manifest.version, "0.9.0");
    assert_eq!(item.package.source, Source::Market);
    assert_eq!(item.action, OfferAction::Install);
    assert_eq!(s.snapshot().market.notices[id].reason, Error::Revoked);
    assert_eq!(s.snapshot().discovery.len(), 2);
}

#[tokio::test]
async fn an_interrupted_manifest_body_reports_the_transport_timeout() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let mut p = Policy::default()
        .isolated_market(
            &server.source,
            &public(&market.root),
            &public(&market.official),
        )
        .unwrap();
    p.market.timeout_seconds = 1;
    let s = Plugins::new(
        market.dir.path().join("client"),
        "stable",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        p,
        Arc::new(Fake),
        Arc::new(Fake),
    );
    let (reply, ()) = tokio::join!(s.dispatch(Action::RefreshMarket), async {
        let mut stream = server.receive("/index.json", None).await;
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(1250)).await;
    });
    assert!(matches!(reply, Err(Error::Timeout)));
    assert_eq!(s.snapshot().market.error, Some(Error::Timeout));
}
