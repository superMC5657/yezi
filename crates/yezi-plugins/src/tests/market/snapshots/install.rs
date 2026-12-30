use super::*;
#[cfg(all(windows, target_arch = "x86_64"))]
mod managed;

const ECHO: &str = "example.echo";

fn download(s: &Plugins, id: &str, request: &str) -> Action {
    Action::Download {
        id: id.into(),
        digest: offer(s, id).package.digest,
        request: request.into(),
    }
}
async fn fetch(server: &Server, s: &Plugins, market: &Market, id: &str) -> Preview {
    let action = download(s, id, "fetch");
    let name = offer(s, id).package.digest + ".zip";
    let (reply, ()) = tokio::join!(s.dispatch(action), async {
        let mut connection = server.receive(&format!("/{name}"), None).await;
        let bytes = fs::read(market.dir.path().join(&name)).unwrap();
        assert_eq!(s.snapshot().market.downloads[id].total, bytes.len());
        respond(&mut connection, "200 OK", "", &bytes).await;
    });
    let Reply::Preview(preview) = reply.unwrap() else {
        panic!()
    };
    *preview
}
async fn commit(s: &Plugins, preview: Preview) -> Result<Reply> {
    s.dispatch(Action::Install {
        token: preview.token,
        enable: true,
    })
    .await
}

#[tokio::test]
async fn a_signed_download_is_only_a_preview_and_an_update_rotates_its_own_consent() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let one = fetch(&server, &s, &market, ECHO).await;
    assert_eq!(one.package.source, Source::Market);
    assert!(one.current.is_none());
    assert!(s.snapshot().market.downloads.is_empty() && s.snapshot().plugins.is_empty());
    commit(&s, one).await.unwrap();
    assert!(s.snapshot().runtime.pid.is_none());
    let old = prompt(&s, ECHO, "once").await;
    assert!(!old.granted);
    let mut next = echo();
    next["version"] = json!("1.1.0");
    next["permissions"]["content"] = json!(["readme", "changelog"]);
    market.doc["sequence"] = json!(2);
    market.publish(next);
    market.doc["packages"][1]["record"]["requires"] = json!([
        "content.readme",
        "content.changelog",
        "result.markdown",
        "result.text"
    ]);
    sync(&server, &s, &market).await;
    assert_eq!(offer(&s, ECHO).action, OfferAction::Update);
    let upgrade = fetch(&server, &s, &market, ECHO).await;
    assert_eq!(
        upgrade
            .current
            .as_ref()
            .unwrap()
            .package
            .manifest
            .permissions
            .content
            .len(),
        1
    );
    assert_eq!(upgrade.package.manifest.permissions.content.len(), 2);
    assert_eq!(s.snapshot().plugins[ECHO].package.manifest.version, "1.0.0");
    commit(&s, upgrade).await.unwrap();
    assert!(s
        .dispatch(Action::Run {
            permit: old.permit,
            access: Access::Once
        })
        .await
        .is_err());
    let s = server.open(&market, "stable");
    assert_eq!(s.snapshot().plugins[ECHO].package.manifest.version, "1.1.0");
    assert!(!prompt(&s, ECHO, "again").await.granted);
    s.dispatch(Action::Rollback { id: ECHO.into() })
        .await
        .unwrap();
    assert_eq!(s.snapshot().plugins[ECHO].package.manifest.version, "1.0.0");
    assert!(s.snapshot().plugins[ECHO].enabled);
    assert!(s.snapshot().runtime.pid.is_none());
}

fn authorize(id: &str, request: &str) -> Action {
    Action::Authorize {
        id: id.into(),
        command: "echo".into(),
        reference: reference(),
        request: request.into(),
        locale: "en-US".into(),
    }
}

#[tokio::test]
async fn a_revoked_id_blocks_every_import_and_cancels_new_approved_permissions_before_execution() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let item = fetch(&server, &s, &market, ECHO).await;
    commit(&s, item).await.unwrap();
    let before = prompt(&s, ECHO, "approved").await;
    let mut next = echo();
    next["version"] = json!("1.1.0");
    market.doc["sequence"] = json!(2);
    market.publish(next);
    sync(&server, &s, &market).await;
    let pending = fetch(&server, &s, &market, ECHO).await;
    let path = market.dir.path().join(
        market.doc["packages"][0]["record"]["path"]
            .as_str()
            .unwrap(),
    );
    market.doc["sequence"] = json!(3);
    market.doc["revocations"] = json!([{"scope":"id","id":ECHO}]);
    sync(&server, &s, &market).await;
    assert!(commit(&s, pending).await.is_err());
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: before.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    for client in [s, server.open(&market, "stable")] {
        let snapshot = client.snapshot();
        assert!(!snapshot.plugins[ECHO].enabled);
        assert_eq!(snapshot.market.installed[ECHO].reason, Error::Revoked);
        assert!(snapshot.plugins[ECHO].grants.is_empty());
        assert!(client.dispatch(authorize(ECHO, "later")).await.is_err());
        assert!(matches!(
            client
                .dispatch(Action::Preview { path: path.clone() })
                .await,
            Err(Error::Revoked)
        ));
        assert!(matches!(
            client
                .dispatch(Action::Enable {
                    id: ECHO.into(),
                    enabled: true
                })
                .await,
            Err(Error::Revoked)
        ));
        assert!(client.snapshot().runtime.pid.is_none());
    }
    let s = server.open(&market, "stable");
    s.dispatch(Action::Remove {
        id: ECHO.into(),
        purge: true,
    })
    .await
    .unwrap();
    assert!(matches!(
        s.dispatch(Action::Preview { path }).await,
        Err(Error::Revoked)
    ));
}

#[tokio::test]
async fn delisting_withdraws_pending_downloads_but_retains_installed_commands() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    market.doc["sequence"] = json!(2);
    let mut next = echo();
    next["version"] = json!("1.1.0");
    market.publish(next);
    sync(&server, &s, &market).await;
    let update = fetch(&server, &s, &market, ECHO).await;
    market.doc["sequence"] = json!(3);
    for item in market.doc["packages"].as_array_mut().unwrap() {
        item["listed"] = json!(false);
    }
    sync(&server, &s, &market).await;
    assert!(commit(&s, update).await.is_err());
    for client in [s, server.open(&market, "stable")] {
        let snapshot = client.snapshot();
        assert!(snapshot.plugins[ECHO].enabled);
        assert_eq!(snapshot.market.installed[ECHO].reason, Error::Delisted);
        assert!(!snapshot.market.installed[ECHO].blocked);
        assert!(!snapshot
            .discovery
            .iter()
            .any(|o| o.package.manifest.id == ECHO));
        assert!(!prompt(&client, ECHO, "after-withdrawal").await.granted);
    }
}

#[tokio::test]
async fn revoked_local_and_offline_bundled_previews_are_invalidated_by_the_same_history() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let s = server.open(&market, "stable");
    let path = market.dir.path().join("local.zip");
    let bytes = zip(VALID);
    fs::write(&path, &bytes).unwrap();
    let first = preview(&s, &path).await;
    let bundled = || Action::Bundled {
        name: "dev.yezi.digest".into(),
    };
    let Reply::Preview(second) = s.dispatch(bundled()).await.unwrap() else {
        panic!()
    };
    market.doc["revocations"] = json!([
        {"scope":"digest","sha256":digest(&bytes)},
        {"scope":"version","id":"dev.yezi.digest","version":"1.1.0"}
    ]);
    sync(&server, &s, &market).await;
    assert!(matches!(commit(&s, first).await, Err(Error::Expired)));
    assert!(matches!(commit(&s, *second).await, Err(Error::Expired)));
    for client in [s, server.open(&market, "stable")] {
        assert!(matches!(
            client.dispatch(bundled()).await,
            Err(Error::Revoked)
        ));
        assert!(matches!(
            client
                .dispatch(Action::Preview { path: path.clone() })
                .await,
            Err(Error::Revoked)
        ));
        assert!(client.snapshot().plugins.is_empty());
        assert_eq!(
            offer(&client, "dev.yezi.translate").action,
            OfferAction::Install
        );
    }
}

#[tokio::test]
async fn revoked_rollback_and_cleared_approvals_stay_denied_after_restart() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let s = server.open(&market, "stable");
    let path = market.dir.path().join("local.zip");
    fs::write(&path, zip(VALID)).unwrap();
    install(&s, &path, true).await;
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.1.0"))).unwrap();
    install(&s, &path, true).await;
    market.doc["revocations"] = json!([{"scope":"version","id":ECHO,"version":"1.0.0"}]);
    sync(&server, &s, &market).await;
    for client in [s, server.open(&market, "stable")] {
        let snapshot = client.snapshot();
        assert_eq!(json!(snapshot.market)["rollback"][ECHO], "revoked");
        assert!(!snapshot.market.installed.contains_key(ECHO));
        assert!(matches!(
            client.dispatch(Action::Rollback { id: ECHO.into() }).await,
            Err(Error::Revoked)
        ));
        assert_eq!(
            client.snapshot().plugins[ECHO].package.manifest.version,
            "1.1.0"
        );
        assert!(client
            .dispatch(authorize(ECHO, "still-active"))
            .await
            .is_ok());
    }
}

#[tokio::test]
async fn server_disconnect_truncation_redirect_or_wrong_archive_leaves_the_installed_version_intact(
) {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    let old = s.snapshot().plugins[ECHO].generation.clone();
    let mut next = echo();
    next["version"] = json!("1.1.0");
    market.doc["sequence"] = json!(2);
    market.publish(next);
    sync(&server, &s, &market).await;
    let file = offer(&s, ECHO).package.digest + ".zip";
    let bytes = fs::read(market.dir.path().join(&file)).unwrap();
    for status in [
        "disconnect",
        "302 Found",
        "truncated",
        "oversized",
        "replaced",
        "chunked",
    ] {
        let (reply, ()) = tokio::join!(s.dispatch(download(&s, ECHO, "bad")), async {
            let mut stream = server.receive(&format!("/{file}"), None).await;
            match status {
                "disconnect" => (),
                "302 Found" => {
                    respond(
                        &mut stream,
                        status,
                        "Location: http://127.0.0.1:1/a.zip\r\n",
                        &bytes,
                    )
                    .await
                }
                "truncated" => respond(&mut stream, "200 OK", "", &bytes[..bytes.len() - 1]).await,
                "oversized" => respond(&mut stream, "200 OK", "", &vec![0; bytes.len() + 1]).await,
                "replaced" => respond(&mut stream, "200 OK", "", &vec![0; bytes.len()]).await,
                _ => {
                    let mut data=format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n",bytes.len()+1).into_bytes();
                    data.extend(&bytes);
                    data.extend_from_slice(b"X\r\n0\r\n\r\n");
                    stream.write_all(&data).await.unwrap();
                }
            }
        });
        assert!(reply.is_err(), "{status}");
        assert_eq!(s.snapshot().plugins[ECHO].generation, old);
        assert!(s.snapshot().market.downloads.is_empty());
    }
    let pending = fetch(&server, &s, &market, ECHO).await;
    let stage = market.dir.path().join("client/plugins/stable/staging");
    let path = fs::read_dir(&stage)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&path, b"replaced").unwrap();
    assert!(commit(&s, pending).await.is_err());
    assert_eq!(s.snapshot().plugins[ECHO].generation, old);
    assert!(!path.exists());
}

#[tokio::test]
async fn active_download_shows_progress_and_cancels_without_leaving_a_preview() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let file = offer(&s, ECHO).package.digest + ".zip";
    let bytes = fs::read(market.dir.path().join(&file)).unwrap();
    let (reply, ()) = tokio::join!(s.dispatch(download(&s, ECHO, "initial")), async {
        let mut stream = server.receive(&format!("/{file}"), None).await;
        stream
            .write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len()).as_bytes(),
            )
            .await
            .unwrap();
        stream.write_all(&bytes[..48]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while s.snapshot().market.downloads[ECHO].received != 48 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            s.dispatch(download(&s, ECHO, "repeat")).await,
            Err(Error::Busy)
        ));
        s.dispatch(Action::Cancel {
            request: "initial".into(),
        })
        .await
        .unwrap();
        let _ = stream.write_all(&bytes[48..]).await;
    });
    assert!(matches!(reply, Err(Error::Cancelled)));
    assert!(s.snapshot().plugins.is_empty() && s.snapshot().market.downloads.is_empty());
    let pending = fetch(&server, &s, &market, ECHO).await;
    s.dispatch(Action::Cancel {
        request: "fetch".into(),
    })
    .await
    .unwrap();
    assert!(commit(&s, pending).await.is_err());
    assert!(s.snapshot().plugins.is_empty());
}

#[tokio::test]
async fn a_new_policy_or_uninstall_during_download_cannot_resurrect_an_installation() {
    for remove in [false, true] {
        let mut market = Market::new();
        let server = Server::start(&mut market).await;
        market.publish(echo());
        let s = server.open(&market, "stable");
        sync(&server, &s, &market).await;
        commit(&s, fetch(&server, &s, &market, ECHO).await)
            .await
            .unwrap();
        market.doc["sequence"] = json!(2);
        let mut next = echo();
        next["version"] = json!("1.2.0");
        market.publish(next);
        sync(&server, &s, &market).await;
        let file = offer(&s, ECHO).package.digest + ".zip";
        let bytes = fs::read(market.dir.path().join(&file)).unwrap();
        let (reply, ()) = tokio::join!(s.dispatch(download(&s, ECHO, "update")), async {
            let mut stream = server.receive(&format!("/{file}"), None).await;
            stream
                .write_all(
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len())
                        .as_bytes(),
                )
                .await
                .unwrap();
            if remove {
                s.dispatch(Action::Remove {
                    id: ECHO.into(),
                    purge: true,
                })
                .await
                .unwrap();
            } else {
                market.doc["sequence"] = json!(3);
                market.doc["packages"][1]["reviewed"] = json!(false);
                sync(&server, &s, &market).await;
            }
            let _ = stream.write_all(&bytes).await;
        });
        assert!(reply.is_err());
        assert_eq!(s.snapshot().plugins.is_empty(), remove);
        assert!(s.snapshot().market.downloads.is_empty());
        if !remove {
            assert_eq!(s.snapshot().plugins[ECHO].package.manifest.version, "1.0.0");
            assert!(s.snapshot().plugins[ECHO].enabled);
            assert_eq!(s.snapshot().market.notices[ECHO].reason, Error::Unreviewed);
        }
    }
}

#[tokio::test]
async fn only_the_trusted_official_channel_can_cross_bundle_boundaries_and_purge_both_slots() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    publish_official(&mut market, "1.2.0");
    let id = "dev.yezi.translate";
    let s = server.open(&market, "stable");
    let Reply::Preview(original) = s
        .dispatch(Action::Bundled { name: id.into() })
        .await
        .unwrap()
    else {
        panic!()
    };
    let original_digest = original.package.digest.clone();
    commit(&s, *original).await.unwrap();
    sync(&server, &s, &market).await;
    assert_eq!(offer(&s, id).action, OfferAction::Update);
    let upgrade = fetch(&server, &s, &market, id).await;
    assert_eq!(
        upgrade.current.as_ref().unwrap().package.source,
        Source::Bundled
    );
    commit(&s, upgrade).await.unwrap();
    let s = server.open(&market, "stable");
    assert_eq!(s.snapshot().plugins[id].package.source, Source::Market);
    assert_eq!(offer(&s, id).action, OfferAction::Installed);
    s.dispatch(Action::Rollback { id: id.into() })
        .await
        .unwrap();
    assert_eq!(s.snapshot().plugins[id].package.digest, original_digest);
    assert!(s.snapshot().plugins[id].grants.is_empty());
    s.dispatch(Action::Remove {
        id: id.into(),
        purge: true,
    })
    .await
    .unwrap();
    let dir = market.dir.path().join("client/plugins/stable/installed");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[tokio::test]
async fn identical_local_bytes_do_not_become_market_installations_or_transfer_settings() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let mut m = echo();
    m["settings"] = json!([{"kind":"text","title":"Format","id":"format","default":"original"}]);
    market.publish(m);
    let path = market.dir.path().join(
        market.doc["packages"][0]["record"]["path"]
            .as_str()
            .unwrap(),
    );
    let s = server.open(&market, "stable");
    install(&s, &path, true).await;
    s.dispatch(Action::Configure {
        id: ECHO.into(),
        settings: Map::from([("format".into(), "my local setting".into())]),
    })
    .await
    .unwrap();
    sync(&server, &s, &market).await;
    assert_eq!(s.snapshot().market.notices[ECHO].reason, Error::Identity);
    assert_eq!(s.snapshot().plugins[ECHO].package.source, Source::Local);
    s.dispatch(Action::Remove {
        id: ECHO.into(),
        purge: false,
    })
    .await
    .unwrap();
    let new = fetch(&server, &s, &market, ECHO).await;
    assert_eq!(new.settings["format"], "original");
    commit(&s, new).await.unwrap();
    assert!(!prompt(&s, ECHO, "market-confirm").await.granted);
    assert!(matches!(
        s.dispatch(Action::Preview { path }).await,
        Err(Error::Identity)
    ));
}

#[tokio::test]
async fn build_metadata_cannot_evade_a_revoked_release_version() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.doc["revocations"] = json!([{"scope":"version","id":ECHO,"version":"1.0.0"}]);
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let path = market.dir.path().join("repacked.zip");
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.0.0+repack"))).unwrap();
    assert!(matches!(
        s.dispatch(Action::Preview { path }).await,
        Err(Error::Revoked)
    ));
}

#[tokio::test]
async fn upgrade_disclosure_detects_changed_range_and_fields_even_when_requires_is_unchanged() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    let mut first = compare();
    first["commands"][0]["input"]["max"] = json!(2);
    first["commands"][0]["input"]["fields"] = json!(["license"]);
    market.publish(first);
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    let old = fetch(&server, &s, &market, "example.compare").await;
    assert!(old.changes.is_empty());
    commit(&s, old).await.unwrap();
    market.doc["sequence"] = json!(2);
    let mut next = compare();
    next["version"] = json!("1.1.0");
    market.publish(next);
    sync(&server, &s, &market).await;
    let update = fetch(&server, &s, &market, "example.compare").await;
    assert_eq!(
        json!(update.changes),
        json!(["selection_range", "selection_fields"])
    );
}

#[tokio::test]
async fn an_upgrade_preview_separates_command_routes_from_risk_changes() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("sample.zip");
    let mut old: Value = serde_json::from_str(CONTENT_V2).unwrap();
    old["paid"] = json!(false);
    old["forwarding"] = json!(false);
    old["permissions"]["network"][0]["service"] = json!("example");
    fs::write(&path, zip(&old.to_string())).unwrap();
    install(&s, &path, true).await;
    let mut new: Value = serde_json::from_str(CONTENT_V2).unwrap();
    new["version"] = json!("1.1.0");
    new["commands"][0]["id"] = json!("new-command");
    fs::write(&path, zip(&new.to_string())).unwrap();
    let update = preview(&s, &path).await;
    assert_eq!(
        json!(update.changes),
        json!(["commands", "network", "forwarding", "paid"])
    );
}

#[tokio::test]
async fn expired_previews_free_their_staging_file_without_a_second_operation() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let mut p = Policy::default()
        .isolated_market(
            &server.source,
            &public(&market.root),
            &public(&market.official),
        )
        .unwrap();
    p.preview_seconds = 1;
    let s = Plugins::new(
        market.dir.path().join("client"),
        "stable",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        p,
        Arc::new(Fake),
        Arc::new(Fake),
    );
    sync(&server, &s, &market).await;
    let pending = fetch(&server, &s, &market, ECHO).await;
    let path = market.dir.path().join("client/plugins/stable/staging");
    assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
    tokio::time::timeout(Duration::from_secs(3), async {
        while fs::read_dir(&path).unwrap().count() > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert!(matches!(commit(&s, pending).await, Err(Error::Expired)));
}

#[tokio::test]
async fn idle_windows_withdraw_expired_previews_and_notify_both_open_and_restored_clients() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    market.doc["expires"] = json!(yezi_model::now_secs() + 2);
    sync(&server, &s, &market).await;
    let staged = fetch(&server, &s, &market, ECHO).await;
    assert_eq!(json!(s.snapshot().market)["reviews"], json!(["fetch"]));
    let b = server.open(&market, "stable");
    assert_eq!(b.snapshot().market.state, MarketState::Cached);
    let (first, second) = (s.revision(), b.revision());
    tokio::time::timeout(Duration::from_secs(4), async {
        while s.revision() == first || b.revision() == second {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("signed expiry should notify clients without a refresh");
    for client in [&s, &b] {
        assert_eq!(json!(client.snapshot().market)["reviews"], json!([]));
        assert_eq!(client.snapshot().market.state, MarketState::Expired);
        assert_eq!(offer(client, ECHO).action, OfferAction::Conflict);
    }
    assert_eq!(
        fs::read_dir(market.dir.path().join("client/plugins/stable/staging"))
            .unwrap()
            .count(),
        0
    );
    assert!(matches!(commit(&s, staged).await, Err(Error::Expired)));
}

#[tokio::test]
async fn a_failed_official_download_exposes_the_bundled_version_until_refresh() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    publish_official(&mut market, "1.2.0");
    let s = server.open(&market, "stable");
    let id = "dev.yezi.translate";
    server
        .refresh(&s, None, "200 OK", "ETag: \"good\"\r\n", &market.signed())
        .await
        .unwrap();
    let name = offer(&s, id).package.digest + ".zip";
    let (reply, ()) = tokio::join!(s.dispatch(download(&s, id, "fetch")), async {
        let mut stream = server.receive(&format!("/{name}"), None).await;
        respond(&mut stream, "503 Down", "", &[]).await;
    });
    assert!(matches!(reply, Err(Error::Download)));
    assert_eq!(offer(&s, id).package.source, Source::Bundled);
    assert_eq!(offer(&s, id).action, OfferAction::Install);
    assert_eq!(s.snapshot().market.notices[id].reason, Error::Download);
    assert_eq!(s.snapshot().market.state, MarketState::Verified);
    let Reply::Preview(local) = s
        .dispatch(Action::Bundled { name: id.into() })
        .await
        .unwrap()
    else {
        panic!()
    };
    commit(&s, *local).await.unwrap();
    server
        .refresh(
            &s,
            Some("\"good\""),
            "304 Not Modified",
            "ETag: \"good\"\r\n",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(offer(&s, id).package.source, Source::Market);
    assert_eq!(offer(&s, id).action, OfferAction::Update);
    assert!(!s.snapshot().market.notices.contains_key(id));
}

#[tokio::test]
async fn installation_status_agrees_with_dispatch_when_the_current_origin_lacks_a_release() {
    let mut market = Market::new();
    let first = Server::start(&mut market).await;
    market.publish(echo());
    let s = first.open(&market, "stable");
    sync(&first, &s, &market).await;
    commit(&s, fetch(&first, &s, &market, ECHO).await)
        .await
        .unwrap();
    drop(s);
    let second = Server::start(&mut market).await;
    let s = second.open(&market, "stable");
    assert!(matches!(
        s.dispatch(authorize(ECHO, "unavailable")).await,
        Err(Error::History)
    ));
    assert_eq!(
        json!(s.snapshot().market)["installed"][ECHO],
        json!({"reason":"history","blocked":true})
    );
    market.doc["packages"] = json!([]);
    sync(&second, &s, &market).await;
    assert!(matches!(
        s.dispatch(authorize(ECHO, "unpublished")).await,
        Err(Error::Identity)
    ));
    assert_eq!(
        json!(s.snapshot().market)["installed"][ECHO],
        json!({"reason":"identity","blocked":true})
    );
}

#[tokio::test]
async fn an_official_delisting_withdraws_exactly_the_matching_bundled_release_but_keeps_installations(
) {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    let id = "dev.yezi.translate";
    let action = || Action::Bundled { name: id.into() };
    let s = server.open(&market, "stable");
    let fresh = server.open(&market, "preview");
    let Reply::Preview(p) = s.dispatch(action()).await.unwrap() else {
        panic!()
    };
    commit(&s, *p).await.unwrap();
    let Reply::Preview(old) = fresh.dispatch(action()).await.unwrap() else {
        panic!()
    };
    publish_official(&mut market, "1.2.0");
    market.doc["packages"][1]["listed"] = json!(false);
    sync(&server, &fresh, &market).await;
    assert_eq!(offer(&fresh, id).package.source, Source::Bundled);
    market.doc["sequence"] = json!(2);
    market.doc["packages"][0]["listed"] = json!(false);
    sync(&server, &fresh, &market).await;
    sync(&server, &s, &market).await;
    assert!(commit(&fresh, *old).await.is_err());
    for client in [&s, &fresh, &server.open(&market, "preview")] {
        let snap = client.snapshot();
        assert!(snap.discovery.iter().all(|o| o.package.manifest.id != id));
        assert_eq!(snap.shelves.builtin[0], id);
        assert_eq!(snap.market.notices[id].reason, Error::Delisted);
        assert!(!snap.shelves.discover.iter().any(|v| v == id));
        assert!(matches!(
            client.dispatch(action()).await,
            Err(Error::Delisted)
        ));
        assert_eq!(
            offer(client, "dev.yezi.digest").action,
            OfferAction::Install
        );
    }
    let installed = s.snapshot();
    assert!(installed.plugins[id].enabled);
    assert_eq!(installed.market.installed[id].reason, Error::Delisted);
    assert!(!installed.market.installed[id].blocked);
    market.doc["sequence"] = json!(3);
    market.doc["packages"][0]["listed"] = json!(true);
    sync(&server, &fresh, &market).await;
    assert_eq!(offer(&fresh, id).action, OfferAction::Install);
    assert!(fresh.dispatch(action()).await.is_ok());
}

#[tokio::test]
async fn a_record_with_an_unpinned_author_cannot_withdraw_the_bundled_release() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    market.doc["packages"][0]["listed"] = json!(false);
    market.official = keypair();
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    assert_eq!(offer(&s, "dev.yezi.translate").action, OfferAction::Install);
    assert!(s
        .dispatch(Action::Bundled {
            name: "dev.yezi.translate".into()
        })
        .await
        .is_ok());
}

#[tokio::test]
async fn shelves_separate_official_plugins_from_the_market_and_updates_match_offers() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    official_source(&mut market);
    let id = "dev.yezi.translate";
    let s = server.open(&market, "stable");
    let enable = |id: &str| Action::Enable {
        id: id.into(),
        enabled: true,
    };
    let bundled = s.snapshot().shelves;
    assert_eq!(bundled.builtin.len(), 4);
    assert!(bundled.discover.is_empty() && bundled.installed.is_empty());
    s.dispatch(enable(id)).await.unwrap();
    publish_official(&mut market, "1.2.0");
    sync(&server, &s, &market).await;
    let snap = s.snapshot();
    assert_eq!(snap.updates, [id]);
    assert_eq!(offer(&s, id).action, OfferAction::Update);
    assert_eq!(snap.shelves.builtin, bundled.builtin);

    commit(&s, fetch(&server, &s, &market, id).await)
        .await
        .unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.plugins[id].package.source, Source::Market);
    assert_eq!(snap.shelves.builtin, bundled.builtin);
    assert!(snap.shelves.installed.is_empty() && snap.updates.is_empty());
}

#[tokio::test]
async fn an_installed_market_plugin_stays_in_discover_and_restricted_entries_never_count() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    market.publish(echo());
    let s = server.open(&market, "stable");
    sync(&server, &s, &market).await;
    assert_eq!(s.snapshot().shelves.discover, [ECHO]);
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    let both = s.snapshot().shelves;
    assert_eq!(both.discover, [ECHO]);
    assert_eq!(both.installed, [ECHO]);
    market.doc["sequence"] = json!(2);
    let version = echo()["version"].clone();
    market.doc["revocations"] = json!([{"scope":"version","id":ECHO,"version":version}]);
    sync(&server, &s, &market).await;
    let snap = s.snapshot();
    assert_eq!(snap.market.notices[ECHO].reason, Error::Revoked);
    assert_eq!(snap.shelves, both);
    assert!(snap.updates.is_empty());
    let Reply::Snapshot(none) = s
        .dispatch(Action::Discover {
            query: "no such plugin".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(none.shelves.discover.is_empty());
}
