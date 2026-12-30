use super::*;

const ID: &str = "dev.yezi.sample";
const ZIP: &str = "sample.zip";

fn index(dir: &Path, version: &str, history: &[String]) -> Value {
    let package = entry(dir, ID, ZIP, version, history);
    json!({"format":1,"packages":[package]})
}
fn entry(dir: &Path, id: &str, file: &str, version: &str, history: &[String]) -> Value {
    let mut m: Value = serde_json::from_str(CONTENT_V2).unwrap();
    m["id"] = json!(id);
    m["version"] = json!(version);
    let bytes = zip(&m.to_string());
    fs::write(dir.join(file), &bytes).unwrap();
    json!({
        "id":id,"publisher":m["publisher"],"official":true,"version":version,
        "summary":"样例","summary_en":"Sample","icon":"languages","api":2,"requires":m["requires"],
        "bytes":bytes.len(),"sha256":digest(&bytes),"path":file,"manifest":m,"history":history
    })
}
fn start(dir: &Path, index: &Value) -> Plugins {
    let bytes = encode(index);
    fs::write(dir.join("index.json"), &bytes).unwrap();
    let policy = Policy {
        bundled_index_sha256: digest(&bytes),
        ..Default::default()
    };
    Plugins::new(
        dir.join("data"),
        "preview",
        dir.to_owned(),
        policy,
        Arc::new(Fake),
        Arc::new(Fake),
    )
}
fn offer() -> Action {
    Action::Bundled { name: ID.into() }
}
async fn bundled(s: &Plugins) -> String {
    let Reply::Preview(pre) = s.dispatch(offer()).await.unwrap() else {
        panic!()
    };
    assert!(pre.package.source == Source::Bundled);
    pre.token
}
async fn confirm(s: &Plugins, enable: bool) {
    let token = bundled(s).await;
    s.dispatch(Action::Install { token, enable }).await.unwrap();
}

#[tokio::test]
async fn only_the_pinned_index_can_offer_an_official_identity() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let i = index(dir, "1.0.0", &[]);
    let unknown = service(dir);
    assert!(matches!(
        unknown
            .dispatch(Action::Preview {
                path: dir.join(ZIP)
            })
            .await,
        Err(Error::Identity)
    ));
    let s = start(dir, &i);
    let snapshot = s.snapshot();
    assert!(!snapshot.bundle_error);
    assert_eq!(snapshot.discovery[0].action, OfferAction::Install);
    assert!(snapshot.plugins.is_empty());
    let token = bundled(&s).await;
    fs::write(dir.join("index.json"), b"{}").unwrap();
    assert!(s
        .dispatch(Action::Install {
            token,
            enable: true
        })
        .await
        .is_err());
    assert!(s.snapshot().plugins.is_empty());
    let failed = s.dispatch(offer()).await.unwrap_err();
    assert_eq!(serde_json::to_value(failed).unwrap(), "bundle");
    assert!(s.snapshot().bundle_error);
    assert!(s.snapshot().runtime.pid.is_none());
}

#[tokio::test]
async fn index_identity_capabilities_and_resources_are_rechecked() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    for (field, value) in [
        ("api", json!(1)),
        ("id", json!("dev.yezi.another")),
        ("publisher", json!("Unknown")),
        ("official", json!(false)),
        ("version", json!("1.1.0")),
        ("path", json!("../sample.zip")),
        ("requires", json!(["settings.dynamic"])),
        ("bytes", json!(1)),
        ("sha256", json!("0".repeat(64))),
        ("manifest", json!({"api":1})),
        ("icon", json!("unknown")),
    ] {
        let mut doc = index(dir, "1.0.0", &[]);
        doc["packages"][0][field] = value;
        let s = start(dir, &doc);
        assert!(s.snapshot().bundle_error, "{field}");
        assert!(s.dispatch(offer()).await.is_err(), "{field}");
    }
    let i = index(dir, "1.0.0", &[]);
    let s = start(dir, &i);
    confirm(&s, true).await;
    fs::write(dir.join(ZIP), b"wrong").unwrap();
    let error = s
        .dispatch(Action::Options {
            id: ID.into(),
            key: "route".into(),
            locale: "en-US".into(),
            request: "check".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(serde_json::to_value(error).unwrap(), "bundle");
    assert_eq!(
        serde_json::to_value(s.dispatch(offer()).await.unwrap_err()).unwrap(),
        "bundle"
    );
    assert!(s.snapshot().runtime.pid.is_none());
}

#[tokio::test]
async fn client_refresh_never_installs_downgrades_or_enables_on_its_own() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let first = index(dir, "1.0.0", &[]);
    let s = start(dir, &first);
    confirm(&s, true).await;
    s.dispatch(Action::Configure {
        id: ID.into(),
        settings: Map::from([("route".into(), "group/A".into())]),
    })
    .await
    .unwrap();
    s.dispatch(Action::Enable {
        id: ID.into(),
        enabled: false,
    })
    .await
    .unwrap();
    let old = s.snapshot().plugins[ID].package.digest.clone();
    s.shutdown().await;
    let second = index(dir, "2.0.0", std::slice::from_ref(&old));
    let s = start(dir, &second);
    let snap = s.snapshot();
    assert_eq!(snap.discovery.len(), 1);
    assert_eq!(snap.discovery[0].action, OfferAction::Update);
    assert_eq!(snap.plugins[ID].package.digest, old);
    confirm(&s, true).await;
    let loaded = s.snapshot();
    assert_eq!(loaded.discovery[0].action, OfferAction::Installed);
    assert_eq!(loaded.plugins[ID].settings["route"], "group/A");
    assert!(!loaded.plugins[ID].enabled);
    assert!(s.dispatch(offer()).await.is_err());
    s.dispatch(Action::Rollback { id: ID.into() })
        .await
        .unwrap();
    assert_eq!(s.snapshot().plugins[ID].package.digest, old);
    s.dispatch(Action::Remove {
        id: ID.into(),
        purge: false,
    })
    .await
    .unwrap();
    s.shutdown().await;
    let s = start(dir, &second);
    let snap = s.snapshot();
    assert!(snap.plugins.is_empty());
    assert_eq!(snap.discovery[0].action, OfferAction::Install);
    assert!(snap.runtime.pid.is_none());
}

#[tokio::test]
async fn failed_manual_upgrade_keeps_both_installed_versions_and_previous_can_be_restored() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let pair = |version: &str, approved: &[String]| {
        json!({"format":1,"packages":[
            entry(dir,ID,ZIP,version,approved),
            entry(dir,"dev.yezi.extra","extra.zip","1.0.0",&[])
        ]})
    };
    let s = start(dir, &pair("1.0.0", &[]));
    confirm(&s, true).await;
    let Reply::Preview(pre) = s
        .dispatch(Action::Bundled {
            name: "dev.yezi.extra".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    s.dispatch(Action::Install {
        token: pre.token,
        enable: true,
    })
    .await
    .unwrap();
    let first = s.snapshot();
    let approved = [first.plugins[ID].package.digest.clone()];
    let extra = &first.plugins["dev.yezi.extra"].package;
    s.shutdown().await;

    let next = pair("1.1.0", &approved);
    let s = start(dir, &next);
    let offers = s.snapshot().discovery;
    assert_eq!(offers[0].action, OfferAction::Update);
    assert_eq!(offers[1].action, OfferAction::Installed);
    let token = bundled(&s).await;
    let bytes = fs::read(dir.join(ZIP)).unwrap();
    fs::write(dir.join(ZIP), b"incomplete").unwrap();
    assert!(s
        .dispatch(Action::Install {
            token,
            enable: false
        })
        .await
        .is_err());
    let retained = s.snapshot();
    assert_eq!(retained.plugins[ID].package.digest, approved[0]);
    assert_eq!(
        retained.plugins["dev.yezi.extra"].package.digest,
        extra.digest
    );
    fs::write(dir.join(ZIP), bytes).unwrap();
    confirm(&s, false).await;
    assert!(s.snapshot().plugins[ID].enabled);
    assert_eq!(s.snapshot().plugins[ID].package.manifest.version, "1.1.0");
    s.dispatch(Action::Rollback { id: ID.into() })
        .await
        .unwrap();
    let restored = s.snapshot();
    assert_eq!(restored.plugins[ID].package.digest, approved[0]);
    assert_eq!(
        restored.plugins["dev.yezi.extra"].package.digest,
        extra.digest
    );
    assert!(restored.runtime.pid.is_none());
}

#[tokio::test]
async fn metadata_only_versions_are_never_an_upgrade() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let service = service(dir);
    let local = dir.join("local.zip");
    let mut sample: Value = serde_json::from_str(CONTENT_V2).unwrap();
    sample["version"] = json!("1.0.0+first");
    fs::write(&local, zip(&sample.to_string())).unwrap();
    install(&service, &local, true).await;
    sample["version"] = json!("1.0.0+second");
    fs::write(&local, zip(&sample.to_string())).unwrap();
    assert!(matches!(
        service.dispatch(Action::Preview { path: local }).await,
        Err(Error::Identity)
    ));
}

#[tokio::test]
async fn setup_is_bound_to_the_exact_committed_generation() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let s = start(dir, &index(dir, "1.0.0", &[]));
    let token = bundled(&s).await;
    let reply = s
        .dispatch(Action::Install {
            token,
            enable: false,
        })
        .await
        .unwrap();
    assert!(matches!(reply, Reply::Done));
    let before = s.snapshot();
    let reply = s
        .dispatch(Action::Enable {
            id: ID.into(),
            enabled: true,
        })
        .await
        .unwrap();
    let after = s.snapshot();
    let payload = serde_json::to_value(&reply).unwrap();
    assert_eq!(
        payload,
        json!({"id":ID,"generation":after.plugins[ID].generation,"revision":after.revision})
    );
    assert!(after.revision > before.revision);
    assert_ne!(before.plugins[ID].generation, after.plugins[ID].generation);
}

#[tokio::test]
async fn invalidated_choices_are_visible_for_correction_but_never_effective_in_callbacks() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let s = start(dir, &index(dir, "1.0.0", &[]));
    confirm(&s, true).await;
    s.dispatch(Action::Configure {
        id: ID.into(),
        settings: [("route".into(), "old".into())].into(),
    })
    .await
    .unwrap();
    let mut item = s.snapshot().plugins[ID].clone();
    assert_eq!(item.context("en-US")["settings"]["route"], "old");
    item.needs_configuration = vec!["route".into()];
    assert!(item.context("en-US")["settings"].get("route").is_none());
    assert_eq!(item.settings["route"], "old");
}

#[tokio::test]
async fn unrelated_legacy_names_remain_local_but_cannot_replace_a_bundled_id() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let i = index(dir, "1.0.0", &[]);
    let s = start(dir, &i);
    let mut legacy: Value = serde_json::from_str(VALID).unwrap();
    legacy["id"] = json!("dev.yezi.notes");
    let path = dir.join("legacy.zip");
    fs::write(&path, zip(&legacy.to_string())).unwrap();
    let key = install(&s, &path, true).await;
    s.shutdown().await;
    let s = start(dir, &i);
    let snap = s.snapshot();
    assert!(snap.plugins[&key].paused.is_none());
    assert_eq!(snap.plugins[&key].package.source, Source::Local);
    assert_eq!(snap.discovery[0].action, OfferAction::Install);
    legacy["id"] = json!(ID);
    fs::write(&path, zip(&legacy.to_string())).unwrap();
    assert!(matches!(
        s.dispatch(Action::Preview { path: path.clone() }).await,
        Err(Error::Identity)
    ));
    fs::remove_file(dir.join(ZIP)).unwrap();
    s.shutdown().await;
    let s = start(dir, &i);
    assert!(s.snapshot().bundle_error);
    assert!(matches!(
        s.dispatch(Action::Preview { path }).await,
        Err(Error::Identity)
    ));
    assert!(s.snapshot().plugins[&key].paused.is_none());
}

#[tokio::test]
async fn text_1_0_upgrade_discloses_chat_and_keeps_language_without_guessing_a_provider() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("plugins/preview");
    fs::create_dir_all(&root).unwrap();
    let legacy: Vec<Value> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/plugins/text-1.0.0.json"
    ))
    .unwrap();
    let mut records = Map::new();
    for item in legacy {
        let manifest = Manifest::parse(&encode(&item["manifest"])).unwrap();
        let mut settings = manifest.migrate(&Settings::new());
        settings.insert("model".into(), "saved/model".into());
        if let Some(value) = settings.get_mut("target") {
            *value = "en-US".into();
        }
        records.insert(
            manifest.id.clone(),
            json!({
                "package":{"source":"bundled", "manifest":manifest,"digest":item["digest"]},
                "settings":settings,"enabled":true,"generation":nonce()
            }),
        );
    }
    fs::write(root.join("registry.json"), encode(&records)).unwrap();
    let s = Plugins::new(
        dir.path().into(),
        "preview",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake),
    );
    for id in records.keys() {
        let Reply::Preview(p) = s
            .dispatch(Action::Bundled { name: id.clone() })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            p.current.as_ref().unwrap().package.manifest.version,
            "1.0.0"
        );
        assert!(p.current.as_ref().unwrap().paused.is_none());
        assert!(p.changes.contains(&Change::Chat));
        assert!(!p.changes.contains(&Change::Commands));
        assert!(!p.settings.contains_key("model"));
        if id.ends_with("translate") {
            assert_eq!(p.settings["target"], "en-US");
        }
        s.dispatch(Action::Install {
            token: p.token,
            enable: true,
        })
        .await
        .unwrap();
        let snapshot = s.snapshot();
        let installed = &snapshot.plugins[id];
        assert!(installed.provider_missing);
        assert_eq!(installed.settings, p.settings);
        assert_eq!(
            installed.previous.as_ref().unwrap().digest,
            records[id]["package"]["digest"]
        );
        assert_eq!(snapshot.plugins.len(), 2);
    }
    s.shutdown().await;
}

#[tokio::test]
async fn distributed_packages_upgrade_only_on_request_and_rollback_to_the_original_bytes() {
    let source = std::env::var_os("YEZI_TEST_ORIGINALS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"));
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let original = fs::read(source.join("index.json")).unwrap();
    let policy = Policy::default();
    assert_eq!(digest(&original), policy.bundled_index_sha256);
    let s = Plugins::new(
        data.clone(),
        "preview",
        source.clone(),
        policy,
        Arc::new(Fake),
        Arc::new(Fake),
    );
    let mut future: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(future["packages"].as_array().unwrap().len(), 4);
    let mut originals = Vec::new();
    for item in future["packages"].as_array_mut().unwrap() {
        let id = item["id"].as_str().unwrap().to_owned();
        let filename = item["path"].as_str().unwrap().to_owned();
        let bytes = fs::read(source.join(&filename)).unwrap();
        let Reply::Preview(preview) = s
            .dispatch(Action::Bundled { name: id.clone() })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(preview.package.digest, digest(&bytes));
        s.dispatch(Action::Install {
            token: preview.token,
            enable: true,
        })
        .await
        .unwrap();
        let mut settings = s.snapshot().plugins[&id].settings.clone();
        if preview.package.manifest.provides_chat() {
            settings.insert("model".into(), "isolated/route".into());
        }
        s.dispatch(if preview.package.manifest.permissions.endpoint.is_some() {
            Action::ConfigureEndpoint {
                id: id.clone(),
                generation: s.snapshot().plugins[&id].generation.clone(),
                settings,
                api_key: None,
            }
        } else {
            Action::Configure {
                id: id.clone(),
                settings,
            }
        })
        .await
        .unwrap();
        // Only a separate, inert future version is constructed. The previous version
        // is the exact installed archive, independently pinned by the current client.
        item["version"] = json!("10.0.0");
        item["manifest"]["version"] = item["version"].clone();
        item["history"] = json!([digest(&bytes)]);
        let new_zip = zip(&item["manifest"].to_string());
        fs::write(dir.path().join(filename), &new_zip).unwrap();
        item["sha256"] = json!(digest(&new_zip));
        item["bytes"] = json!(new_zip.len());
        originals.push((id, bytes, digest(&new_zip)));
    }
    s.shutdown().await;
    let s = start(dir.path(), &future);
    assert!(s
        .snapshot()
        .discovery
        .iter()
        .all(|o| o.action == OfferAction::Update));
    for (id, bytes, new_digest) in &originals {
        assert_eq!(s.snapshot().plugins[id].package.digest, digest(bytes));
        let Reply::Preview(preview) = s
            .dispatch(Action::Bundled { name: id.clone() })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(s.snapshot().plugins[id].package.digest, digest(bytes));
        s.dispatch(Action::Install {
            token: preview.token,
            enable: true,
        })
        .await
        .unwrap();
        assert_eq!(&s.snapshot().plugins[id].package.digest, new_digest);
        s.dispatch(Action::Rollback { id: id.clone() })
            .await
            .unwrap();
        let current = &s.snapshot().plugins[id];
        assert_eq!(current.package.digest, digest(bytes));
        if current.package.manifest.provides_chat() {
            assert_eq!(current.settings["model"], "isolated/route");
        } else {
            assert!(!current.settings.contains_key("model"));
        }
        assert_eq!(
            &fs::read(package::version(
                &data.join("plugins/preview"),
                &current.package
            ))
            .unwrap(),
            bytes
        );
    }
    assert!(s.snapshot().runtime.pid.is_none());
    s.shutdown().await;
}

fn enable(id: &str, enabled: bool) -> Action {
    Action::Enable {
        id: id.into(),
        enabled,
    }
}
fn disk(dir: &Path) -> PathBuf {
    dir.join("data/plugins/preview/registry.json")
}

#[tokio::test]
async fn first_enable_commits_once_and_grants_or_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let s = start(dir, &index(dir, "1.0.0", &[]));
    let before = s.snapshot();
    let reply = s.dispatch(enable(ID, true)).await.unwrap();
    let after = s.snapshot();
    let item = &after.plugins[ID];
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(
        serde_json::to_value(&reply).unwrap(),
        json!({"id":ID,"generation":item.generation,"revision":after.revision})
    );
    assert!(item.enabled && item.grants.is_empty() && item.previous.is_none());
    assert_eq!(item.package.source, Source::Bundled);
    assert_eq!(after.discovery[0].action, OfferAction::Installed);
    assert!(after.runtime.pid.is_none());
    assert_eq!(after.runtime.state, RuntimeState::Missing);
    let saved: Value = serde_json::from_slice(&fs::read(disk(dir)).unwrap()).unwrap();
    assert_eq!(saved[ID]["enabled"], true);
    assert!(saved[ID].get("tone").is_none());
    for id in ["dev.yezi.unknown", "dev:dev.yezi.sample", "example.other"] {
        assert!(matches!(
            s.dispatch(enable(id, true)).await,
            Err(Error::Disabled)
        ));
    }
}

#[tokio::test]
async fn turning_off_an_unregistered_bundle_is_not_an_installation() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let s = start(dir, &index(dir, "1.0.0", &[]));
    assert!(matches!(
        s.dispatch(enable(ID, false)).await,
        Err(Error::Disabled)
    ));
    assert!(s.snapshot().plugins.is_empty() && !disk(dir).exists());
}

#[tokio::test]
async fn concurrent_first_enables_leave_one_complete_registration() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let i = index(dir, "1.0.0", &[]);
    let s = start(dir, &i);
    let stale = bundled(&s).await;
    let (a, b) = tokio::join!(s.dispatch(enable(ID, true)), s.dispatch(enable(ID, true)));
    assert!(a.is_ok() && b.is_ok());
    assert!(matches!(
        s.dispatch(Action::Install {
            token: stale,
            enable: true
        })
        .await,
        Err(Error::Stale)
    ));
    let generation = s.snapshot().plugins[ID].generation.clone();
    s.shutdown().await;
    let s = start(dir, &i);
    assert_eq!(s.snapshot().plugins.len(), 1);
    assert_eq!(s.snapshot().plugins[ID].generation, generation);
    assert!(s.snapshot().plugins[ID].enabled);
}

#[tokio::test]
async fn a_failed_first_enable_leaves_the_plugin_unregistered() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let i = index(dir, "1.0.0", &[]);

    // The archive changes after the client verified it at startup.
    let s = start(dir, &i);
    let good = fs::read(dir.join(ZIP)).unwrap();
    fs::write(dir.join(ZIP), b"changed").unwrap();
    assert!(matches!(
        s.dispatch(enable(ID, true)).await,
        Err(Error::Bundle)
    ));
    assert!(s.snapshot().plugins.is_empty() && !disk(dir).exists());
    fs::write(dir.join(ZIP), good).unwrap();

    // The registry cannot be replaced.
    fs::create_dir_all(disk(dir)).unwrap();
    assert!(s.dispatch(enable(ID, true)).await.is_err());
    assert!(s.snapshot().plugins.is_empty());
    fs::remove_dir(disk(dir)).unwrap();

    // The client is closing.
    let (reply, ()) = tokio::join!(s.dispatch(enable(ID, true)), s.shutdown());
    let registered = s.snapshot().plugins.contains_key(ID);
    assert_eq!(reply.is_ok(), registered);
    assert!(s.dispatch(enable(ID, true)).await.is_err() || registered);
    let s = start(dir, &i);
    assert_eq!(s.snapshot().plugins.contains_key(ID), registered);
    s.dispatch(enable(ID, true)).await.unwrap();
    assert!(s.snapshot().plugins[ID].enabled);
}

#[cfg(windows)]
#[tokio::test]
async fn turning_off_keeps_settings_and_key_while_purging_forgets_them() {
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        Plugins::new(
            dir.path().into(),
            "preview",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
            Policy::default(),
            Arc::new(Fake),
            Arc::new(Fake),
        )
    };
    let id = "dev.yezi.openai";
    let s = open();
    assert!(matches!(
        s.dispatch(enable(id, true)).await.unwrap(),
        Reply::Setup(_)
    ));
    s.dispatch(Action::ConfigureEndpoint {
        id: id.into(),
        generation: s.snapshot().plugins[id].generation.clone(),
        settings: Settings::from([
            ("endpoint".into(), "https://example.org/v1".into()),
            ("model".into(), "custom/model".into()),
        ]),
        api_key: Some("fixture-key".to_owned().into()),
    })
    .await
    .unwrap();
    s.dispatch(enable(id, false)).await.unwrap();
    s.shutdown().await;
    let s = open();
    assert!(matches!(
        s.dispatch(enable(id, true)).await.unwrap(),
        Reply::Done
    ));
    let kept = s.snapshot().plugins[id].clone();
    assert!(kept.enabled && kept.has_api_key);
    assert_eq!(kept.settings["model"], "custom/model");
    s.dispatch(Action::Remove {
        id: id.into(),
        purge: true,
    })
    .await
    .unwrap();
    let cleared = s.snapshot();
    assert!(!cleared.plugins.contains_key(id));
    assert!(cleared.shelves.builtin.iter().any(|v| v == id));
    s.dispatch(enable(id, true)).await.unwrap();
    let fresh = &s.snapshot().plugins[id];
    assert!(!fresh.has_api_key);
    assert!(!fresh.settings.values().any(|v| v.contains("example.org")));
    assert_ne!(
        fresh.settings.get("model").map(String::as_str),
        Some("custom/model")
    );
}

#[tokio::test]
async fn shelves_follow_the_index_and_survive_damaged_archives() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let mut extra = entry(dir, "dev.yezi.extra", "extra.zip", "1.0.0", &[]);
    extra["icon"] = json!("bird");
    let first = entry(dir, ID, ZIP, "1.0.0", &[]);
    let i = json!({"format":1,"packages":[first, extra]});
    let builtin = [ID, "dev.yezi.extra"];
    let s = start(dir, &i);
    assert_eq!(s.snapshot().shelves.builtin, builtin);
    assert!(s.snapshot().shelves.discover.is_empty());
    assert_eq!(s.snapshot().official, ["dev.yezi.extra", ID]);
    let mut raw: Value = serde_json::from_str(VALID).unwrap();
    raw["id"] = json!("example.local");
    let path = dir.join("local.zip");
    fs::write(&path, zip(&raw.to_string())).unwrap();
    let local = install(&s, &path, true).await;
    s.dispatch(enable("dev.yezi.extra", true)).await.unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.shelves.builtin, builtin);
    assert_eq!(snap.shelves.installed, std::slice::from_ref(&local));
    assert!(snap.updates.is_empty());
    assert!(!snap.official.contains(&local) && snap.connect.is_none());
    assert_eq!(snap.discovery[0].tone, 0);
    assert_eq!(snap.discovery[1].tone, 3);
    assert_eq!(snap.plugins["dev.yezi.extra"].tone, Some(3));
    assert_eq!(snap.plugins[&local].tone, Some(hashed_tone(&local)));

    let Reply::Snapshot(found) = s
        .dispatch(Action::Discover {
            query: "dev.yezi.extra".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(found.shelves.builtin, ["dev.yezi.extra"]);
    assert!(found.shelves.installed.is_empty());
    s.shutdown().await;

    fs::write(dir.join("extra.zip"), b"damaged").unwrap();
    let s = start(dir, &i);
    let snap = s.snapshot();
    assert!(snap.bundle_error);
    assert_eq!(snap.shelves.builtin, builtin);
    assert_eq!(snap.plugins["dev.yezi.extra"].tone, Some(3));
    assert_eq!(snap.shelves.installed, std::slice::from_ref(&local));
    s.shutdown().await;

    fs::write(dir.join("index.json"), b"{}").unwrap();
    let s = service_with_bundles(dir);
    let snap = s.snapshot();
    assert_eq!(snap.shelves.builtin, ["dev.yezi.extra"]);
    assert_eq!(snap.shelves.installed, [local]);
}
fn service_with_bundles(dir: &Path) -> Plugins {
    Plugins::new(
        dir.join("data"),
        "preview",
        dir.to_owned(),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake),
    )
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn development_instances_belong_to_installed_and_cannot_copy_a_bundled_id() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    let i = index(dir, "1.0.0", &[]);
    let source = dir.join("source");
    fs::create_dir_all(&source).unwrap();
    let mut manifest = i["packages"][0]["manifest"].clone();
    for (name, text) in [
        ("plugin.json", manifest.to_string()),
        ("index.js", "export default {}".into()),
        ("README.md", "doc".into()),
        ("LICENSE", "test".into()),
    ] {
        fs::write(source.join(name), text).unwrap();
    }
    let s = start(dir, &i);
    let develop = || Action::Develop {
        path: source.clone(),
    };
    assert!(matches!(s.dispatch(develop()).await, Err(Error::Identity)));
    manifest["id"] = json!("example.dev");
    fs::write(source.join("plugin.json"), manifest.to_string()).unwrap();
    let Reply::Preview(p) = s.dispatch(develop()).await.unwrap() else {
        panic!()
    };
    s.dispatch(Action::Install {
        token: p.token,
        enable: true,
    })
    .await
    .unwrap();
    let snap = s.snapshot();
    assert_eq!(snap.shelves.builtin, [ID]);
    assert_eq!(snap.shelves.installed, ["dev:example.dev"]);
    assert!(!snap.plugins.contains_key(ID));
}

#[test]
fn a_missing_provider_leads_to_one_already_on_then_to_one_without_other_software() {
    let offer = |json: &str| Offer {
        package: Package {
            manifest: Manifest::parse(json.as_bytes()).unwrap(),
            source: Source::Bundled,
            digest: "fixture".into(),
        },
        action: OfferAction::Install,
        icon: OfferIcon::Plug,
        tone: 2,
        summary: String::new(),
        summary_en: None,
    };
    let magpie = offer(include_str!("../../../../plugins/magpie/plugin.json"));
    let direct = offer(include_str!("../../../../plugins/openai/plugin.json"));
    let ids = [&magpie, &direct].map(|o| o.package.manifest.id.clone());
    let mut snap = Snapshot {
        discovery: vec![magpie.clone(), direct],
        ..Default::default()
    };
    assert_eq!(snap.connect(), None);
    snap.shelves.builtin = ids[..1].to_vec();
    assert_eq!(snap.connect().as_ref(), Some(&ids[0]));
    snap.shelves.builtin = ids.to_vec();
    assert_eq!(snap.connect().as_ref(), Some(&ids[1]));
    let on = Installed::new(magpie.package, None, Default::default(), true);
    snap.plugins.insert(ids[0].clone(), on);
    assert_eq!(snap.connect().as_ref(), Some(&ids[0]));
}
