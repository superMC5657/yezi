use super::*;

fn chat_service(dir: &Path) -> Plugins {
    Plugins::new(
        dir.into(),
        "preview",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake),
    )
}

async fn bundled(s: &Plugins, name: &str) -> String {
    let Reply::Preview(p) = s
        .dispatch(Action::Bundled {
            name: format!("dev.yezi.{name}"),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    s.dispatch(Action::Install {
        token: p.token,
        enable: true,
    })
    .await
    .unwrap();
    p.id
}

fn authorize(id: &str) -> Action {
    Action::Authorize {
        id: id.into(),
        command: if id.ends_with("digest") {
            "digest-readme"
        } else {
            "translate-readme"
        }
        .into(),
        request: nonce(),
        locale: "en-US".into(),
        reference: reference(),
    }
}

async fn provider(s: &Plugins, dir: &Path, id: &str, script: &str) -> String {
    let mut m: Value =
        serde_json::from_str(include_str!("../../../../plugins/magpie/plugin.json")).unwrap();
    m["id"] = json!(id);
    m["publisher"] = json!("Example");
    m["settings"] = json!([]);
    m["requires"] = json!([]);
    m["permissions"]["network"] = json!([]);
    m["forwarding"] = json!(false);
    m["paid"] = json!(false);
    let path = dir.join(format!("{id}.zip"));
    fs::write(&path, package(&m.to_string(), script, None)).unwrap();
    install(s, &path, true).await
}

#[tokio::test]
async fn chat_requires_a_configured_provider_and_binds_its_generation() {
    let dir = tempfile::tempdir().unwrap();
    let s = chat_service(dir.path());
    let id = bundled(&s, "translate").await;
    assert!(matches!(
        s.dispatch(authorize(&id)).await,
        Err(Error::ProviderRequired)
    ));
    let magpie = bundled(&s, "magpie").await;
    assert!(matches!(
        s.dispatch(authorize(&id)).await,
        Err(Error::ProviderRequired)
    ));
    let configure = |model: &str| Action::Configure {
        id: magpie.clone(),
        settings: Map::from([("model".into(), model.into())]),
    };
    s.dispatch(configure("alpha")).await.unwrap();
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    let there = Delivery {
        hosts: vec!["127.0.0.1".into()],
        model: Some("alpha".into()),
        forwarding: true,
        paid: true,
    };
    assert_eq!(p.delivery, there);
    assert_eq!(p.chat_provider.unwrap().settings["model"], "alpha");
    assert!(!p.plugin.settings.contains_key("model"));
    s.dispatch(configure("beta")).await.unwrap();
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    let other = provider(&s, dir.path(), "test.alternative", "export default {}").await;
    assert!(matches!(
        s.dispatch(authorize(&id)).await,
        Err(Error::ProviderRequired)
    ));
    s.dispatch(Action::Configure {
        id: magpie.clone(),
        settings: Map::from([
            ("model".into(), "beta".into()),
            ("ai.default".into(), "true".into()),
        ]),
    })
    .await
    .unwrap();
    let Reply::Prompt(default) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert_eq!(default.chat_provider.unwrap().package.manifest.id, magpie);
    s.dispatch(Action::Configure {
        id: id.clone(),
        settings: Map::from([("ai.provider".into(), other.clone())]),
    })
    .await
    .unwrap();
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert_eq!(p.chat_provider.unwrap().package.manifest.id, other);
    s.dispatch(Action::Enable {
        id: other,
        enabled: false,
    })
    .await
    .unwrap();
    assert!(matches!(
        s.dispatch(authorize(&id)).await,
        Err(Error::ProviderRequired)
    ));
    assert!(s.snapshot().runtime.pid.is_none());
}

#[test]
fn chat_cannot_chain_providers_or_forward_catalog_selections() {
    let mut m: Value =
        serde_json::from_str(include_str!("../../../../plugins/magpie/plugin.json")).unwrap();
    m["requires"].as_array_mut().unwrap().push(json!("ai.chat"));
    assert!(Manifest::parse(&encode(&m)).is_err());
    let mut m: Value = serde_json::from_str(SELECTION_V2).unwrap();
    m["requires"].as_array_mut().unwrap().push(json!("ai.chat"));
    assert!(Manifest::parse(&encode(&m)).is_err());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn default_permits_survive_unrelated_changes_but_not_a_default_switch() {
    let dir = tempfile::tempdir().unwrap();
    permissions::provision(dir.path());
    let s = chat_service(dir.path());
    let id = bundled(&s, "translate").await;
    let marker = dir.path().join("started");
    let release = dir.path().join("release");
    let script = r#"export default {commands:{},provides:{"ai.chat":async ({request})=>{
        await Bun.write(MARKER,"started")
        const deadline = Date.now() + 10000
        while (!await Bun.file(RELEASE).exists() && Date.now() < deadline) await Bun.sleep(10)
        return request.system.startsWith("Translate") ? request.input :
          JSON.stringify({purpose:request.input,capabilities:[],requirements:[]})
    }}}"#
        .replace("MARKER", &json!(marker).to_string())
        .replace("RELEASE", &json!(release).to_string());
    let first = provider(&s, dir.path(), "test.first", &script).await;
    let select = |id: String| Action::Configure {
        id,
        settings: Map::from([("ai.default".into(), "true".into())]),
    };
    s.dispatch(select(first.clone())).await.unwrap();
    let Reply::Prompt(prompt) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    let other = provider(&s, dir.path(), "test.other", "export default {}").await;
    let (result, ()) = tokio::join!(
        s.dispatch(Action::Run {
            permit: prompt.permit,
            access: Access::Always
        }),
        async {
            tokio::time::timeout(Duration::from_secs(10), async {
                while !marker.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            s.dispatch(Action::Enable {
                id: other.clone(),
                enabled: false,
            })
            .await
            .unwrap();
            fs::write(&release, "done").unwrap();
        }
    );
    assert!(matches!(result, Ok(Reply::Output(_))));
    s.dispatch(Action::Enable {
        id: other.clone(),
        enabled: true,
    })
    .await
    .unwrap();
    let Reply::Prompt(prompt) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert!(prompt.granted);
    let pinned = bundled(&s, "digest").await;
    s.dispatch(Action::Configure {
        id: pinned.clone(),
        settings: Map::from([("ai.provider".into(), first)]),
    })
    .await
    .unwrap();
    let Reply::Prompt(explicit) = s.dispatch(authorize(&pinned)).await.unwrap() else {
        panic!()
    };
    s.dispatch(Action::Run {
        permit: explicit.permit,
        access: Access::Always,
    })
    .await
    .unwrap();
    s.dispatch(select(other.clone())).await.unwrap();
    let Reply::Prompt(explicit) = s.dispatch(authorize(&pinned)).await.unwrap() else {
        panic!()
    };
    assert!(explicit.granted);
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: prompt.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert!(!p.granted);
    assert_eq!(p.chat_provider.unwrap().package.manifest.id, other);
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64", debug_assertions))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn development_provider_restores_last_loaded_version_after_two_bad_reloads() {
    let dir = tempfile::tempdir().unwrap();
    permissions::provision(dir.path());
    let s = chat_service(dir.path());
    let id = bundled(&s, "translate").await;
    let path = dir.path().join("dev");
    fs::create_dir(&path).unwrap();
    for file in ["README.md", "LICENSE"] {
        fs::write(path.join(file), "fixture").unwrap();
    }
    let mut manifest = json!({
        "id":"example.dev","name":"Development","version":"1.0.0","api":2,"entry":"index.js",
        "purpose":"Test","paid":false,"forwarding":false,"permissions":{"network":[]},
        "requires":[],"provides":["ai.chat"],"commands":[],
        "settings":[{"id":"route","title":"Route","kind":"text","default":"good"}]
    });
    let mut original = String::new();
    for version in 0..3 {
        manifest["version"] = json!(format!("1.0.{version}"));
        if version != 0 {
            manifest["settings"] = json!([]);
        }
        fs::write(path.join("plugin.json"), encode(&manifest)).unwrap();
        fs::write(
            path.join("index.js"),
            if version == 0 {
                r#"export default {commands:{},provides:{"ai.chat":({request})=>request.input}}"#
            } else {
                "export default {commands:{}}"
            },
        )
        .unwrap();
        let Reply::Preview(p) = s
            .dispatch(Action::Develop { path: path.clone() })
            .await
            .unwrap()
        else {
            panic!()
        };
        if version == 0 {
            original = p.package.digest.clone();
        }
        s.dispatch(Action::Install {
            token: p.token,
            enable: true,
        })
        .await
        .unwrap();
        if version == 1 {
            continue;
        }
        let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
            panic!()
        };
        let result = s
            .dispatch(Action::Run {
                permit: p.permit,
                access: Access::Once,
            })
            .await;
        if version == 0 {
            assert!(matches!(result, Ok(Reply::Output(_))));
        } else {
            assert!(matches!(result, Err(Error::ServiceUnavailable)));
        }
    }
    let restored = &s.snapshot().plugins["dev:example.dev"];
    assert_eq!(restored.package.digest, original);
    assert_eq!(restored.settings["route"], "good");
    assert!(restored.paused.is_none());
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Ok(Reply::Output(_))
    ));
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn both_bundled_consumers_use_an_independent_provider_and_drop_stale_grants() {
    let dir = tempfile::tempdir().unwrap();
    permissions::provision(dir.path());
    let s = chat_service(dir.path());
    let other = provider(
        &s,
        dir.path(),
        "test.offline",
        r#"export default { commands:{},provides:{
      "ai.chat":({request, input, settings})=>{
        if(input || Object.keys(settings).length || !request.system) throw Error()
        return request.system.startsWith("Translate") ? request.input :
          JSON.stringify({purpose:request.input,capabilities:[],requirements:[]})
      }
    }}"#,
    )
    .await;
    for name in ["translate", "digest"] {
        let id = bundled(&s, name).await;
        let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
            panic!()
        };
        let result = s
            .dispatch(Action::Run {
                permit: p.permit,
                access: Access::Always,
            })
            .await
            .unwrap();
        let Reply::Output(out) = result else { panic!() };
        assert_eq!(out["content"], BODY);
        let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
            panic!()
        };
        assert!(p.granted);
    }
    s.dispatch(Action::Remove {
        id: other,
        purge: true,
    })
    .await
    .unwrap();
    assert!(s.snapshot().plugins.values().all(|p| p.grants.is_empty()));
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn disabling_a_busy_provider_cancels_delivery_and_keeps_the_consumer_usable() {
    let dir = tempfile::tempdir().unwrap();
    permissions::provision(dir.path());
    let s = chat_service(dir.path());
    let id = bundled(&s, "translate").await;
    let entered = dir.path().join("entered");
    let script = r#"export default {commands:{},provides:{
        async "ai.chat"({request}) {
            await Bun.write(MARKER,"entered")
            await Bun.sleep(5000)
            return request.input
        }
    }}"#
    .replace("MARKER", &serde_json::to_string(&entered).unwrap());
    let slow = provider(&s, dir.path(), "test.slow", &script).await;
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    let run = s.dispatch(Action::Run {
        permit: p.permit,
        access: Access::Session,
    });
    let (result, ()) = tokio::join!(run, async {
        tokio::time::timeout(Duration::from_secs(8), async {
            while !entered.is_file() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        s.dispatch(Action::Enable {
            id: slow,
            enabled: false,
        })
        .await
        .unwrap();
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    let snapshot = s.snapshot();
    assert!(snapshot.plugins[&id].grants.is_empty());
    assert!(snapshot.plugins[&id].paused.is_none());
    assert!(snapshot.plugins[&id].provider_missing);
    let broken = provider(
        &s,
        dir.path(),
        "test.broken",
        "export default {commands:{}}",
    )
    .await;
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::ServiceUnavailable)
    ));
    let snapshot = s.snapshot();
    assert_eq!(snapshot.plugins[&broken].paused.as_deref(), Some("Load"));
    assert!(snapshot.plugins[&id].paused.is_none());
    provider(
        &s,
        dir.path(),
        "test.ok",
        r#"export default {commands:{},provides:{"ai.chat":({request}) => request.input}}"#,
    )
    .await;
    let Reply::Prompt(p) = s.dispatch(authorize(&id)).await.unwrap() else {
        panic!()
    };
    assert!(!p.granted);
    let Reply::Output(out) = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(out["content"], BODY);
    s.shutdown().await;
}

#[tokio::test]
async fn one_changed_setting_keeps_the_others_and_repeating_it_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let s = chat_service(dir.path());
    let direct = bundled(&s, "openai").await;
    let magpie = bundled(&s, "magpie").await;
    let set = |id: &str, key: &str, value: &str| {
        s.dispatch(Action::Configure {
            id: id.into(),
            settings: Map::from([(key.into(), value.into())]),
        })
    };
    let item = |id: &str| s.snapshot().plugins[id].clone();
    s.dispatch(Action::ConfigureEndpoint {
        id: direct.clone(),
        generation: item(&direct).generation,
        settings: Map::from([("endpoint".into(), "https://example.org/v1".into())]),
        api_key: None,
    })
    .await
    .unwrap();
    let endpoint = item(&direct).settings["endpoint"].clone();
    assert_eq!(item(&direct).needs_configuration, ["model"]);
    set(&direct, "model", " custom/model ").await.unwrap();
    set(&direct, "ai.default", "true").await.unwrap();
    let saved = item(&direct);
    assert_eq!(saved.settings["endpoint"], endpoint);
    assert_eq!(saved.settings["model"], "custom/model");
    assert_eq!(saved.settings["ai.default"], "true");
    assert!(saved.needs_configuration.is_empty());

    let revision = s.revision();
    set(&direct, "model", "custom/model").await.unwrap();
    assert_eq!(item(&direct).generation, saved.generation);
    assert_eq!(s.revision(), revision);
    assert!(matches!(
        set(&direct, "endpoint", "https://second.example/v1").await,
        Err(Error::InvalidSetting)
    ));

    set(&magpie, "model", "alpha").await.unwrap();
    set(&magpie, "ai.default", "true").await.unwrap();
    assert_eq!(item(&magpie).settings["model"], "alpha");
    assert!(!item(&direct).settings.contains_key("ai.default"));
    set(&magpie, "model", "").await.unwrap();
    assert!(!item(&magpie).settings.contains_key("model"));
    assert_eq!(item(&magpie).needs_configuration, ["model"]);
    assert_eq!(item(&magpie).settings["ai.default"], "true");
    assert!(s.snapshot().runtime.pid.is_none());
}

#[cfg(windows)]
#[tokio::test]
async fn endpoint_keys_stay_private_across_restart_and_cannot_follow_a_url_change() {
    let dir = tempfile::tempdir().unwrap();
    let s = chat_service(dir.path());
    let direct = bundled(&s, "openai").await;
    let task = bundled(&s, "translate").await;
    let url = "https://example.org/v1";
    let key = "test-private-bearer-321";
    let settings = |endpoint: &str, model: &str| {
        Settings::from([
            ("endpoint".into(), endpoint.into()),
            ("model".into(), model.into()),
        ])
    };
    let change = |s: &Plugins, endpoint: &str, value: Option<&str>| Action::ConfigureEndpoint {
        id: direct.clone(),
        generation: s.snapshot().plugins[&direct].generation.clone(),
        settings: settings(endpoint, "custom/model"),
        api_key: value.map(|v| v.to_owned().into()),
    };
    let first = change(&s, url, Some(key));
    assert!(!format!("{first:?}").contains(key));
    assert!(!json!(first).to_string().contains(key));
    s.dispatch(first).await.unwrap();
    let disk = dir.path().join("plugins/preview/registry.json");
    let saved = fs::read_to_string(&disk).unwrap();
    assert!(saved.contains("protected_key") && !saved.contains(key));
    let snap = json!(s.snapshot()).to_string();
    assert!(!snap.contains(key) && !snap.contains("protected_key"));
    s.shutdown().await;
    drop(s);
    let s = chat_service(dir.path());
    let state = s.snapshot();
    let item = &state.plugins[&direct];
    assert!(item.has_api_key);
    assert!(!item.context("en").to_string().contains(key));
    assert_eq!(
        item.settings["endpoint"],
        "https://example.org/v1/chat/completions"
    );
    let Reply::Prompt(prompt) = s.dispatch(authorize(&task)).await.unwrap() else {
        panic!()
    };
    assert_eq!(prompt.delivery.hosts, ["example.org"]);
    assert_eq!(prompt.delivery.model.as_deref(), Some("custom/model"));
    let visible = json!(prompt).to_string();
    assert!(!visible.contains(key) && !visible.contains("protected_key"));
    assert!(
        visible.contains("custom/model")
            && visible.contains("https://example.org/v1/chat/completions")
    );
    assert!(matches!(
        s.dispatch(change(&s, "https://second.example/v1", None))
            .await,
        Err(Error::ReplaceKey)
    ));
    assert!(matches!(
        s.dispatch(change(&s, url, Some("bad\nkey"))).await,
        Err(Error::InvalidKey)
    ));
    assert!(matches!(
        s.dispatch(Action::Configure {
            id: direct.clone(),
            settings: settings("https://second.example/v1", "x")
        })
        .await,
        Err(Error::InvalidSetting)
    ));
    let stale = change(&s, url, None);
    s.dispatch(change(&s, url, Some("new-test-secret")))
        .await
        .unwrap();
    assert!(matches!(s.dispatch(stale).await, Err(Error::Stale)));
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: prompt.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    s.dispatch(change(&s, url, None)).await.unwrap();
    assert!(s.snapshot().plugins[&direct].has_api_key);
    s.dispatch(change(&s, "https://second.example/v1", Some("")))
        .await
        .unwrap();
    assert!(!s.snapshot().plugins[&direct].has_api_key);
    assert!(!fs::read_to_string(disk).unwrap().contains("protected_key"));
    assert!(s.snapshot().runtime.pid.is_none());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn cancelling_a_delayed_post_signals_both_suspended_workers() {
    let dir = tempfile::tempdir().unwrap();
    permissions::provision(dir.path());
    let s = chat_service(dir.path());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut endpoint: Value =
        serde_json::from_str(include_str!("../../../../plugins/openai/plugin.json")).unwrap();
    let mut consumer: Value =
        serde_json::from_str(include_str!("../../../../plugins/translate/plugin.json")).unwrap();
    endpoint["id"] = json!("fixture.provider");
    consumer["id"] = json!("fixture.translate");
    for (m, name, script) in [
        (
            &mut endpoint,
            "provider",
            r#"export default {commands:{},provides:{"ai.chat":async ({signal,http})=>{
            signal.addEventListener("abort",()=>Bun.write(MARKER,"aborted"))
            return await http.postJson({message:"fixture"})
        }}}"#,
        ),
        (
            &mut consumer,
            "consumer",
            r#"export default {commands:{"translate-changelog":()=>{},"translate-readme":async ({ai,signal})=>{
            signal.addEventListener("abort",()=>Bun.write(MARKER,"aborted"))
            return await ai.chat({input:"fixture",system:"test"})
        }}}"#,
        ),
    ] {
        m["publisher"] = json!("Test");
        let path = dir.path().join(format!("{name}.zip"));
        let script = script.replace("MARKER", &json!(dir.path().join(name)).to_string());
        fs::write(&path, package(&m.to_string(), &script, None)).unwrap();
        install(&s, &path, true).await;
    }
    let provider = "fixture.provider";
    s.dispatch(Action::ConfigureEndpoint {
        id: provider.into(),
        generation: s.snapshot().plugins[provider].generation.clone(),
        settings: Map::from([
            (
                "endpoint".into(),
                format!("http://{}/v1", listener.local_addr().unwrap()),
            ),
            ("model".into(), "fixture".into()),
        ]),
        api_key: None,
    })
    .await
    .unwrap();
    let action = authorize("fixture.translate");
    let Action::Authorize { ref request, .. } = action else {
        panic!()
    };
    let request = request.clone();
    let Reply::Prompt(prompt) = s.dispatch(action).await.unwrap() else {
        panic!()
    };
    let run = s.dispatch(Action::Run {
        permit: prompt.permit,
        access: Access::Once,
    });
    let cancel = async {
        use tokio::io::AsyncReadExt;
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut prefix = [0; 4];
        socket.read_exact(&mut prefix).await.unwrap();
        assert_eq!(&prefix, b"POST");
        s.dispatch(Action::Cancel { request }).await.unwrap();
        socket
    };
    let (result, _socket) =
        tokio::time::timeout(Duration::from_secs(12), async { tokio::join!(run, cancel) })
            .await
            .unwrap();
    assert!(matches!(result, Err(Error::Cancelled)));
    for marker in ["provider", "consumer"] {
        assert_eq!(
            fs::read_to_string(dir.path().join(marker)).unwrap(),
            "aborted"
        );
    }
    s.shutdown().await;
}

#[cfg(windows)]
#[tokio::test]
async fn model_probes_use_draft_or_bound_credentials_and_never_commit() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let dir = tempfile::tempdir().unwrap();
    let s = chat_service(dir.path());
    let id = bundled(&s, "openai").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/custom/v1", listener.local_addr().unwrap());
    let full = format!("{base}/chat/completions");
    let secret = "fixture-only-key";
    let probe = |endpoint: &str, key: Option<&str>| Action::ProbeModels {
        id: id.clone(),
        generation: s.snapshot().plugins[&id].generation.clone(),
        request: nonce(),
        endpoint: endpoint.into(),
        api_key: key.map(|k| k.to_owned().into()),
    };
    let first = probe(&base, Some(secret));
    assert!(!format!("{first:?}").contains(secret));
    assert!(!json!(first).to_string().contains(secret));
    let mut stale = Some(probe(&base, None));
    for (index, (status, body, expected)) in [
        (
            200,
            r#"{"data":[{"id":"org/B"},{"id":"org/B"},{"id":""},{},{"id":"org/A"}]}"#,
            Ok(json!([{"value":"org/B","label":"org/B"},{"value":"org/A","label":"org/A"}])),
        ),
        (200, r#"{"data":[]}"#, Ok(json!([]))),
        (404, "", Err(Error::ModelsUnavailable)),
        (401, "", Err(Error::GatewayAuth)),
        (200, "invalid", Err(Error::ModelsUnavailable)),
        (
            200,
            r#"{"data":[{"id":" bad "}]}"#,
            Err(Error::ModelsUnavailable),
        ),
        (
            200,
            r#"{"data":[{"id":"fixture-only-key"}]}"#,
            Err(Error::InvalidOutput),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let action = match index {
            0 => probe(&base, Some(secret)),
            1 => probe(&full, Some("")),
            _ => probe(&full, None),
        };
        let before = json!(s.snapshot().plugins[&id]);
        let serve = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(headers).unwrap().to_lowercase();
            assert!(headers.starts_with("get /custom/v1/models "));
            if index == 1 {
                assert!(!headers.contains("authorization:"));
            } else {
                assert!(headers.contains("authorization: bearer fixture-only-key\r\n"));
            }
            let response = format!(
                "HTTP/1.1 {status} Test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(s.dispatch(action), serve)
        })
        .await
        .unwrap();
        assert_eq!(
            result.map(|r| {
                let Reply::Output(v) = r else { panic!() };
                v
            }),
            expected
        );
        assert_eq!(json!(s.snapshot().plugins[&id]), before);
        if index == 0 {
            s.dispatch(Action::ConfigureEndpoint {
                id: id.clone(),
                generation: s.snapshot().plugins[&id].generation.clone(),
                settings: Settings::from([
                    ("endpoint".into(), base.clone()),
                    ("model".into(), "manual".into()),
                ]),
                api_key: Some(secret.to_owned().into()),
            })
            .await
            .unwrap();
            assert!(matches!(
                s.dispatch(stale.take().unwrap()).await,
                Err(Error::Stale)
            ));
            assert!(matches!(
                s.dispatch(probe(&format!("{base}/other"), None)).await,
                Err(Error::ReplaceKey)
            ));
        }
    }
    let disable = async {
        let (_stream, _) = listener.accept().await.unwrap();
        s.dispatch(Action::Enable {
            id: id.clone(),
            enabled: false,
        })
        .await
        .unwrap();
    };
    let (late, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(s.dispatch(probe(&base, None)), disable)
    })
    .await
    .unwrap();
    assert!(matches!(late, Err(Error::Cancelled)));
    s.shutdown().await;
}
