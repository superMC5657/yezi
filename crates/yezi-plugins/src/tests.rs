use super::*;
mod bundles;
mod chat;
mod market;
mod permissions;
#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned release ZIP in YEZI_TEST_BUN_ZIP"]
async fn managed_runtime() {
    let dir = tempfile::Builder::new()
        .prefix("插件 runtime ")
        .tempdir()
        .unwrap();
    let p = Arc::new(Policy::default());
    let rt = Arc::new(runtime::Runtime::new(
        dir.path().to_owned(),
        p.clone(),
        Arc::new(|| {}),
    ));
    *rt.fixture.lock().unwrap() = Some(Ok(std::env::var_os("YEZI_TEST_BUN_ZIP").unwrap().into()));
    let a = CancellationToken::new();
    let b = CancellationToken::new();
    let (first, second, _) = tokio::join!(rt.acquire(false, &a), rt.acquire(false, &b), async {
        tokio::time::sleep(Duration::from_millis(25)).await;
        a.cancel()
    });
    assert!(matches!(first, Err(Error::Cancelled)));
    let host = second.unwrap();
    println!("managed PID {}", host.pid);
    let hanging = json!({"generation":"during-load","commands":[],"options":[],"script":"await new Promise(()=>{}); export default {}"});
    let load_stop = CancellationToken::new();
    let (res, _) = tokio::join!(host.call("load", hanging, &load_stop), async {
        tokio::time::sleep(Duration::from_millis(70)).await;
        load_stop.cancel();
    });
    assert!(matches!(res, Err(Error::Cancelled)));
    assert!(host.alive());
    let bad = json!({"generation":"bad","commands":["echo"],"options":[],"script":"export default {commands:{other:()=>0}}"});
    assert_eq!(host.call("load", bad, &b).await, Err(Error::Load));
    assert!(host.alive());
    let params = json!({"generation":"a","commands":["echo"],"options":[],"script":"export default {commands:{echo:({text})=>({type:'text',content:text})}}"});
    host.call("load", params, &b).await.unwrap();
    let output = host
        .call(
            "command",
            json!({"name":"echo","generation":"a","data":{},"context":{"text":"你好"}}),
            &b,
        )
        .await
        .unwrap();
    assert_eq!(output["value"]["content"], "你好");
    let (failed,_)=tokio::join!(host.call("load",json!({"generation":"crash","commands":[],"options":[],"script":"await new Promise(()=>{}); export default {}"}),&b),async{
        tokio::time::sleep(Duration::from_millis(100)).await;
        host.kill().await;
    });
    assert_eq!(failed, Err(Error::Host));
    assert!(rt.current().is_none());
    rt.close(false).await.unwrap();
    let corrupt = dir.path().join("corrupt.zip");
    fs::write(&corrupt, b"wrong build").unwrap();
    *rt.fixture.lock().unwrap() = Some(Ok(corrupt));
    assert!(matches!(rt.acquire(true, &b).await, Err(Error::Integrity)));
    *rt.fixture.lock().unwrap() = Some(Err(Error::Download));
    assert!(matches!(rt.acquire(true, &b).await, Err(Error::Download)));
    rt.acquire(false, &b).await.unwrap();
    rt.close(true).await.unwrap();
    assert!(!dir.path().exists());
}

const VALID: &str = include_str!("../../../tests/fixtures/plugins/valid.json");
const CONTENT_V2: &str = include_str!("../../../tests/fixtures/plugins/content-v2.json");
const SELECTION_V2: &str = include_str!("../../../tests/fixtures/plugins/selection-v2.json");

#[test]
fn catalog_selection_requires_exactly_the_declared_capabilities() {
    let m = Manifest::parse(SELECTION_V2.as_bytes()).unwrap();
    assert_eq!(
        m.capabilities().into_iter().collect::<Vec<_>>(),
        ["catalog.selection", "result.table"]
    );
}

#[test]
fn unsupported_public_interfaces_are_distinct_from_malformed_packages() {
    let mut row: Value = serde_json::from_str(SELECTION_V2).unwrap();
    row["commands"][0]["input"] = json!({"kind":"library.personal"});
    assert_eq!(
        Manifest::parse(&encode(&row)),
        Err(Error::UnsupportedCapability)
    );
    row["commands"][0]["input"] = json!({"kind":false});
    assert_eq!(Manifest::parse(&encode(&row)), Err(Error::InvalidPackage));
}

#[test]
fn author_can_declare_two_different_results_and_a_loopback_dependency() {
    let manifest = Manifest::parse(CONTENT_V2.as_bytes()).unwrap();
    assert_eq!(manifest.api, 2);
    assert_eq!(manifest.commands.len(), 2);
    assert_eq!(manifest.requires.len(), 6);
}
const BODY: &str = "Private marker 055 中文";
struct Fake;
impl Provider for Fake {
    fn resolve(&self, _: &Reference) -> Result<Evidence> {
        Ok(Evidence {
            text: BODY.into(),
            repo: "example/public".into(),
            account: "anonymous".into(),
            session: "1".into(),
        })
    }
}
impl Events for Fake {
    fn changed(&self, _: u64) {}
}
fn service(dir: &Path) -> Plugins {
    Plugins::new(
        dir.to_owned(),
        "preview",
        dir.join("bundled"),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake),
    )
}
fn reference() -> Reference {
    Reference {
        app_id: "example/public".into(),
        language: String::new(),
        kind: Kind::Readme,
        digest: digest(BODY.as_bytes()),
        release_id: None,
        tag: None,
    }
}
fn package(m: &str, js: &str, extra: Option<&str>) -> Vec<u8> {
    use std::io::{Cursor, Write};
    let mut w = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, text) in [
        ("plugin.json", m),
        ("index.js", js),
        ("README.md", "doc"),
        ("LICENSE", "test"),
    ]
    .into_iter()
    .chain(extra.map(|n| (n, "bad")))
    {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(text.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}
fn zip(m: &str) -> Vec<u8> {
    package(
        m,
        "export default {commands:{echo:()=>({type:'text',content:'ok'})}}",
        None,
    )
}
async fn preview(s: &Plugins, path: &Path) -> Preview {
    let Reply::Preview(reply) = s
        .dispatch(Action::Preview {
            path: path.to_owned(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    *reply
}
async fn install(s: &Plugins, path: &Path, enable: bool) -> String {
    let pre = preview(s, path).await;
    s.dispatch(Action::Install {
        token: pre.token,
        enable,
    })
    .await
    .unwrap();
    pre.id
}
async fn prompt(s: &Plugins, id: &str, request: &str) -> Prompt {
    let Reply::Prompt(p) = s
        .dispatch(Action::Authorize {
            id: id.into(),
            command: "echo".into(),
            reference: reference(),
            request: request.into(),
            locale: "zh-CN".into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    *p
}
#[test]
fn api_version_and_strict_manifest() {
    Manifest::parse(VALID.as_bytes()).unwrap();
    assert_eq!(
        Manifest::parse(include_bytes!(
            "../../../tests/fixtures/plugins/invalid.json"
        )),
        Err(Error::UnsupportedApi)
    );
    for (old, new) in [
        ("example.echo", "example"),
        ("index.js", "index.exe"),
        ("1.0.0", "1.0"),
        ("app.readme.actions", "app.changelog.actions"),
        ("app.readme.actions", "unknown"),
        ("\"api\": 1", "\"api\":1,\"api\":1"),
        ("\"api\": 1", "\"api\":1,\"requires\":[\"ui\"]"),
        (
            "\"settings\": []",
            r#""settings":[{"id":"key","title":"token","kind":"secret"}]"#,
        ),
    ] {
        assert!(
            Manifest::parse(VALID.replace(old, new).as_bytes()).is_err(),
            "{new}"
        );
    }
    let mut m: Value = serde_json::from_str(VALID).unwrap();
    m["commands"] = json!([m["commands"][0], m["commands"][0]]);
    assert_eq!(Manifest::parse(&encode(&m)), Err(Error::InvalidPackage));
}
#[test]
fn shared_frames_and_no_free_text() {
    for state in [
        RuntimeState::Unsupported,
        RuntimeState::Preparing,
        RuntimeState::Missing,
        RuntimeState::Ready,
        RuntimeState::Failed,
    ] {
        assert_eq!(json!(state), state.as_str());
    }
    for (kind, key) in [
        (SettingKind::Dynamic, "dynamic"),
        (SettingKind::Enum, "enum"),
        (SettingKind::Text, "text"),
    ] {
        assert_eq!(json!(kind), key);
    }
    for (fixture, expected) in [
        (
            include_str!("../../../tests/fixtures/plugins/rpc-valid.json"),
            true,
        ),
        (
            include_str!("../../../tests/fixtures/plugins/rpc-invalid.json"),
            false,
        ),
    ] {
        let v: Value = serde_json::from_str(fixture).unwrap();
        assert_eq!(
            v == json!({"jsonrpc":"2.0","method":"hello","id":1,"params":{"ipc":IPC}}),
            expected
        );
    }
    assert!(serde_json::from_value::<Reference>(
        json!({"appId":"a/b","kind":"readme","language":"","digest":"x","text":BODY})
    )
    .is_err());
    assert!(serde_json::from_value::<Action>(
        json!({"action":"run","permit":"x","access":"once","isPublic":true})
    )
    .is_err())
}
#[test]
fn archive_identity_paths_size_and_static_entry() {
    let p = Policy::default();
    for name in [
        "../file",
        "Index.js",
        "a.dll",
        "node_modules/a.js",
        "/root",
        "a.exe",
    ] {
        assert!(package::inspect(&package(VALID, "", Some(name)), Source::Local, &p).is_err())
    }
    let mut duplicate = package(VALID, "", Some("Index.js"));
    for i in 0..duplicate.len() - 8 {
        if &duplicate[i..i + 8] == b"Index.js" {
            duplicate[i] = b'i'
        }
    }
    assert!(package::inspect(&duplicate, Source::Local, &p).is_err());
    let official = zip(&VALID.replace("example.", "yezi."));
    assert!(matches!(
        package::inspect(&official, Source::Local, &p),
        Err(Error::Identity)
    ));
    package::inspect(&official, Source::Bundled, &p).unwrap();
    for js in [
        "MZ\0",
        "import x from 'foo';export default x",
        "export default import('https://x')",
        "export default require /* inline */ ('pkg')",
        "export { default } from 'pkg'",
        "export default `value ${import('pkg')}`",
    ] {
        let bytes = package(VALID, js, None);
        let pkg = package::inspect(&bytes, Source::Local, &p).unwrap();
        assert!(package::script(&bytes, &pkg, &p).is_err());
    }
    let literal = package(
        VALID,
        r#"/* import('pkg') */ const message="import(name)"; export {message as default}"#,
        None,
    );
    let pkg = package::inspect(&literal, Source::Local, &p).unwrap();
    package::script(&literal, &pkg, &p).unwrap();
    for p in [
        Policy {
            zip_bytes: 16,
            ..p.clone()
        },
        Policy {
            unpacked_bytes: 8,
            ..p.clone()
        },
        Policy {
            entries: 2,
            ..p.clone()
        },
    ] {
        assert!(matches!(
            package::inspect(&zip(VALID), Source::Local, &p),
            Err(Error::Limit)
        ))
    }
}
#[tokio::test]
async fn transaction_rechecks_bytes_upgrade_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("a.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let pre = preview(&s, &path).await;
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.0.1"))).unwrap();
    let action = || Action::Install {
        token: pre.token.clone(),
        enable: true,
    };
    assert!(s.dispatch(action()).await.is_err());
    assert!(matches!(s.dispatch(action()).await, Err(Error::Expired)));
    let id = install(&s, &path, false).await;
    assert!(!s.snapshot().plugins[&id].enabled);
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.1.0"))).unwrap();
    let (a, b) = tokio::join!(preview(&s, &path), preview(&s, &path));
    let (one, two) = tokio::join!(
        s.dispatch(Action::Install {
            token: a.token,
            enable: true
        }),
        s.dispatch(Action::Install {
            token: b.token,
            enable: true
        })
    );
    assert!(one.is_ok() && matches!(two, Err(Error::Stale)));
    let reopened = service(dir.path());
    let item = reopened.snapshot().plugins[&id].clone();
    assert!(!item.enabled);
    assert_eq!(item.package.manifest.version, "1.1.0");
    let root = dir.path().join("plugins/preview");
    fs::write(package::version(&root, &item.package), "corrupt").unwrap();
    reopened
        .dispatch(Action::Rollback { id: id.clone() })
        .await
        .unwrap();
    assert_eq!(
        reopened.snapshot().plugins[&id].package.manifest.version,
        "1.0.1"
    );
    assert!(reopened
        .dispatch(Action::Rollback { id: id.clone() })
        .await
        .is_err());
    assert!(reopened.snapshot().runtime.pid.is_none());
    assert!(Plugins::new(
        dir.path().into(),
        "stable",
        PathBuf::new(),
        Policy::default(),
        Arc::new(Fake),
        Arc::new(Fake)
    )
    .snapshot()
    .plugins
    .is_empty());
}
#[cfg(windows)]
fn deny_delete(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .unwrap()
}

#[cfg(windows)]
#[tokio::test]
async fn session_revocation_survives_locked_registry_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("a.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let id = install(&s, &path, true).await;
    let p = prompt(&s, &id, "save").await;
    let _ = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always,
        })
        .await;
    assert!(prompt(&s, &id, "before").await.granted);
    let root = dir.path().join("plugins/preview");
    let lock = deny_delete(&root.join("registry.json"));
    s.session_changed();
    drop(lock);
    assert!(!s.snapshot().storage_error);
    let s = service(dir.path());
    assert!(!prompt(&s, &id, "single-lock").await.granted);
    let p = prompt(&s, &id, "save-again").await;
    let _ = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always,
        })
        .await;
    assert!(prompt(&s, &id, "before-both").await.granted);
    let lock = deny_delete(&root.join("registry.json"));
    let grants = deny_delete(&root.join("grants.json"));
    s.session_changed();
    assert!(s.snapshot().plugins[&id].grants.is_empty());
    assert!(s.snapshot().storage_error);
    drop(lock);
    assert!(root.join("revocation.pending").exists());
    let fresh = service(dir.path());
    assert!(!prompt(&fresh, &id, "restart").await.granted);
    assert!(fresh.snapshot().plugins[&id].enabled);
    assert!(!fresh.snapshot().storage_error);
    drop(grants);
    fresh.shutdown().await;
    assert!(!root.join("revocation.pending").exists());
    assert!(!prompt(&service(dir.path()), &id, "again").await.granted);
}

#[tokio::test]
async fn one_shot_authorization_revocation_and_private_store() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("a.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let id = install(&s, &path, true).await;
    let a = prompt(&s, &id, "req").await;
    s.dispatch(Action::Cancel {
        request: "req".into(),
    })
    .await
    .unwrap();
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: a.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    let a = prompt(&s, &id, "req").await;
    let run = || Action::Run {
        permit: a.permit.clone(),
        access: Access::Always,
    };
    assert!(matches!(
        s.dispatch(run()).await,
        Err(Error::Download | Error::Unsupported)
    ));
    assert!(matches!(s.dispatch(run()).await, Err(Error::Expired)));
    let other = service(dir.path());
    assert!(prompt(&other, &id, "allow").await.granted);
    other.session_changed();
    assert!(!prompt(&other, &id, "again").await.granted);
    let pkg = &s.snapshot().plugins[&id].package;
    let p = Policy::default();
    let root = dir.path().join("plugins/preview");
    let data = Map::from([("key".into(), json!(55))]);
    package::save(&root, pkg, &p, &data).unwrap();
    let mut other = pkg.clone();
    other.manifest.id = "example.other".into();
    assert_eq!(package::storage(&root, &other, &p).unwrap().len(), 0);
    for (key, value) in [("../bad", "v".into()), ("key", "a".repeat(p.value_bytes))] {
        assert_eq!(
            package::save(&root, pkg, &p, &Map::from([(key.into(), json!(value))])),
            Err(Error::Storage)
        );
    }
    s.dispatch(Action::Remove {
        id: id.clone(),
        purge: false,
    })
    .await
    .unwrap();
    assert_eq!(package::storage(&root, pkg, &p).unwrap(), data);
    install(&s, &path, true).await;
    assert!(!prompt(&s, &id, "after").await.granted);
    s.dispatch(Action::Remove { id, purge: true })
        .await
        .unwrap();
    assert!(package::storage(&root, pkg, &p).unwrap().is_empty());
}

#[cfg(all(windows, target_arch = "x86_64", debug_assertions))]
mod acceptance {
    use super::*;
    use tokio::time::sleep;
    async fn set(s: &Plugins, id: &str, mode: &str) {
        s.dispatch(Action::Configure {
            id: id.into(),
            settings: Map::from([
                ("mode".into(), mode.into()),
                ("delay_ms".into(), "4000".into()),
            ]),
        })
        .await
        .unwrap();
    }
    async fn run(s: &Plugins, id: &str, req: &str, access: Access) -> Result<String> {
        let p = prompt(s, id, req).await;
        let Reply::Output(v) = s
            .dispatch(Action::Run {
                permit: p.permit,
                access,
            })
            .await?
        else {
            panic!()
        };
        Ok(v["content"].as_str().unwrap().into())
    }
    async fn cancel(s: &Plugins, req: &str) -> Instant {
        sleep(Duration::from_millis(160)).await;
        let t = Instant::now();
        s.dispatch(Action::Cancel {
            request: req.into(),
        })
        .await
        .unwrap();
        t
    }
    async fn develop(s: &Plugins, path: &Path) -> String {
        let Reply::Preview(p) = s
            .dispatch(Action::Develop { path: path.into() })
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
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "set YEZI_TEST_BUN_ZIP and YEZI_TEST_PACKAGES to isolated acceptance fixtures"]
    async fn unknown_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let cases = PathBuf::from(std::env::var_os("YEZI_TEST_PACKAGES").unwrap());
        let s = Plugins::new(
            dir.path().into(),
            "preview",
            dir.path().join("bundled"),
            Policy {
                diagnostics: 2,
                ..Policy::default()
            },
            Arc::new(Fake),
            Arc::new(Fake),
        );
        *s.0.runtime.fixture.lock().unwrap() =
            Some(Ok(std::env::var_os("YEZI_TEST_BUN_ZIP").unwrap().into()));
        let a = install(&s, &cases.join("a.zip"), false).await;
        let b = install(&s, &cases.join("b.zip"), true).await;
        assert!(s.snapshot().runtime.pid.is_none());
        s.dispatch(Action::Enable {
            id: a.clone(),
            enabled: true,
        })
        .await
        .unwrap();
        assert!(s.snapshot().runtime.pid.is_none());
        let option = |id: &str| Action::Options {
            id: id.into(),
            key: "mode".into(),
            request: nonce(),
            locale: "en-US".into(),
        };
        let (one, two) = tokio::join!(s.dispatch(option(&a)), s.dispatch(option(&b)));
        for r in [one, two] {
            let Reply::Output(v) = r.unwrap() else {
                panic!()
            };
            assert!(v.as_array().unwrap().contains(&json!("sync")))
        }
        let pid = s.snapshot().runtime.pid.unwrap();
        println!("a={a}, b={b}, shared pid={pid}");
        set(&s, &a, "literal").await;
        assert_eq!(
            run(&s, &a, "literal", Access::Once).await.unwrap(),
            "import(name)"
        );
        assert_eq!(
            s.snapshot()
                .diagnostics
                .iter()
                .map(|d| d.phase.as_str())
                .collect::<Vec<_>>(),
            ["command", "completed"]
        );
        set(&s, &a, "flood").await;
        let (one, two) = tokio::join!(
            run(&s, &a, "a", Access::Session),
            run(&s, &b, "b", Access::Once)
        );
        assert_eq!(one.unwrap(), BODY);
        assert_eq!(two.unwrap(), BODY);
        assert!(prompt(&s, &a, "saved").await.granted);
        assert!(!prompt(&s, &b, "not-saved").await.granted);
        assert_eq!(s.snapshot().runtime.pid, Some(pid));
        for mode in ["busy", "hang", "delay"] {
            set(&s, &a, mode).await;
            let (r, t, bval) = tokio::join!(
                run(&s, &a, "cancel", Access::Once),
                cancel(&s, "cancel"),
                run(&s, &b, "other", Access::Once)
            );
            assert_eq!(r, Err(Error::Cancelled));
            assert_eq!(bval.unwrap(), BODY);
            println!("{mode} cancellation {:?}, pid={pid}", t.elapsed());
            assert_eq!(s.snapshot().runtime.pid, Some(pid));
        }
        set(&s, &a, "sync").await;
        set(&s, &b, "delay").await;
        let (r, t, bval, queued) = tokio::join!(biased;
            run(&s, &a, "sync", Access::Once),
            cancel(&s, "sync"),
            run(&s, &b, "other", Access::Once),
            run(&s, &b, "queued", Access::Once)
        );
        assert_eq!(r, Err(Error::Cancelled));
        assert_eq!(bval, Err(Error::Host));
        assert_eq!(queued, Err(Error::Host));
        assert!(s.snapshot().runtime.pid.is_none());
        println!("sync global reap {:?}, collateral={bval:?}", t.elapsed());
        set(&s, &b, "echo").await;
        assert_eq!(run(&s, &b, "recovery", Access::Once).await.unwrap(), BODY);
        let next = s.snapshot().runtime.pid.unwrap();
        println!("manual recovery pid={next}");
        assert_ne!(next, pid);
        set(&s, &a, "fail").await;
        assert_eq!(
            run(&s, &a, "fail", Access::Once).await,
            Err(Error::Execution)
        );
        assert!(s.snapshot().plugins[&a].paused.is_some());
        s.dispatch(Action::Enable {
            id: a.clone(),
            enabled: true,
        })
        .await
        .unwrap();
        set(&s, &a, "storage").await;
        set(&s, &b, "storage").await;
        let (r1, r2) = tokio::join!(
            run(&s, &a, "write1", Access::Always),
            run(&s, &a, "write2", Access::Once)
        );
        assert_eq!([r1.unwrap(), r2.unwrap()], ["1", "2"]);
        assert_eq!(run(&s, &b, "isolated", Access::Session).await.unwrap(), "1");
        s.shutdown().await;
        assert!(s.snapshot().runtime.pid.is_none());
        let s = service(dir.path());
        assert!(prompt(&s, &a, "saved").await.granted);
        assert!(!prompt(&s, &b, "transient").await.granted);
        assert_eq!(run(&s, &a, "restart", Access::Once).await.unwrap(), "3");
        assert_eq!(
            preview(&s, &cases.join("upgrade.zip")).await.settings["mode"],
            "storage"
        );
        install(&s, &cases.join("upgrade.zip"), false).await;
        assert!(!prompt(&s, &a, "new-version").await.granted);
        assert_eq!(run(&s, &a, "migrated", Access::Once).await.unwrap(), "4");
        s.dispatch(Action::Rollback { id: a.clone() })
            .await
            .unwrap();
        assert!(!prompt(&s, &a, "old-version").await.granted);
        let path = cases.join("a/dist/dev");
        let dev = develop(&s, &path).await;
        assert_ne!(dev, a);
        assert_eq!(
            run(&s, &dev, "deny", Access::Always).await,
            Err(Error::Denied)
        );
        assert_eq!(run(&s, &dev, "dev", Access::Once).await.unwrap(), BODY);
        let gen = s.snapshot().plugins[&dev].generation.clone();
        develop(&s, &path).await;
        assert_ne!(s.snapshot().plugins[&dev].generation, gen);
        set(&s, &dev, "echo").await;
        let fail = dir.path().join("bad-dev");
        fs::create_dir(&fail).unwrap();
        for file in ["plugin.json", "LICENSE", "README.md"] {
            fs::copy(path.join(file), fail.join(file)).unwrap();
        }
        fs::write(fail.join("index.js"), "export default {commands:{}}").unwrap();
        let manifest = fail.join("plugin.json");
        let mut bad: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        bad["settings"] = json!([]);
        fs::write(&manifest, encode(&bad)).unwrap();
        develop(&s, &fail).await;
        fs::write(
            fail.join("index.js"),
            "export default {commands:{},options:{}}",
        )
        .unwrap();
        develop(&s, &fail).await;
        assert_eq!(
            run(&s, &dev, "failed-load", Access::Once).await,
            Err(Error::Load)
        );
        assert_eq!(run(&s, &dev, "previous", Access::Once).await.unwrap(), BODY);
        assert_eq!(s.snapshot().plugins[&dev].settings["delay_ms"], "4000");
        set(&s, &dev, "delay").await;
        let (r, _) = tokio::join!(run(&s, &dev, "stale", Access::Once), async {
            sleep(Duration::from_millis(100)).await;
            develop(&s, &path).await
        });
        assert_eq!(r, Err(Error::Cancelled));
        set(&s, &a, "delay").await;
        let (r, _) = tokio::join!(run(&s, &a, "revoking", Access::Always), async {
            sleep(Duration::from_millis(100)).await;
            s.dispatch(Action::Revoke { id: a.clone() }).await.unwrap()
        });
        assert_eq!(r, Err(Error::Cancelled));
        assert!(!prompt(&s, &a, "revoked").await.granted);
        assert!(!String::from_utf8(encode(&s.snapshot()))
            .unwrap()
            .contains(BODY));
        for id in [a, b, dev] {
            s.dispatch(Action::Remove { id, purge: true })
                .await
                .unwrap();
        }
        assert!(s.snapshot().plugins.is_empty());
        s.shutdown().await;
        println!("shutdown pid={:?}", s.snapshot().runtime.pid);
        assert!(s.snapshot().runtime.pid.is_none());
    }
}

#[test]
fn sdk_data_bounds_and_nested_sensitive_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = Policy::default();
    let pkg = package::inspect(&zip(VALID), Source::Local, &p).unwrap();
    let nested = json!({"list":[{"body":BODY}]});
    assert!(package::private_value(&nested, &[BODY]));
    assert!(package::private_value(&json!([{"apiKey":"ignored"}]), &[]));
    assert_eq!(
        package::save(
            dir.path(),
            &pkg,
            &p,
            &Map::from([("token".into(), json!("test"))])
        ),
        Err(Error::Storage)
    );
    p.storage_bytes = 16;
    let data = Map::from([("one".into(), json!("a")), ("two".into(), json!("b"))]);
    assert_eq!(
        package::save(dir.path(), &pkg, &p, &data),
        Err(Error::Storage)
    );
}
#[tokio::test]
async fn registry_commit_failure_keeps_the_last_readable_package() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("probe.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let id = install(&s, &path, true).await;
    let before = s.snapshot().plugins[&id].generation.clone();
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.0.1"))).unwrap();
    let next = preview(&s, &path).await;
    let marker = dir.path().join("plugins/preview/registry.json");
    let original = marker.with_extension("original");
    fs::rename(&marker, &original).unwrap();
    fs::create_dir(&marker).unwrap();
    assert!(matches!(
        s.dispatch(Action::Install {
            token: next.token,
            enable: true
        })
        .await,
        Err(Error::Io)
    ));
    assert_eq!(s.snapshot().plugins[&id].generation, before);
    fs::remove_dir(&marker).unwrap();
    fs::rename(&original, &marker).unwrap();
    let restored = service(dir.path());
    assert_eq!(restored.snapshot().plugins[&id].generation, before);
    assert_eq!(
        restored.snapshot().plugins[&id].package.manifest.version,
        "1.0.0"
    );
}
#[tokio::test]
async fn preflight_never_needs_bun_and_unverified_targets_stay_offline() {
    let dir = tempfile::tempdir().unwrap();
    let mut policy = Policy::default();
    policy.targets.clear();
    policy.preview_seconds = 0;
    let s = Plugins::new(
        dir.path().into(),
        "stable",
        PathBuf::new(),
        policy,
        Arc::new(Fake),
        Arc::new(Fake),
    );
    let path = dir.path().join("a.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let token = preview(&s, &path).await.token;
    assert!(matches!(
        s.dispatch(Action::Install {
            token,
            enable: true
        })
        .await,
        Err(Error::Expired)
    ));
    assert!(matches!(
        s.dispatch(Action::Repair { request: nonce() }).await,
        Err(Error::Unsupported)
    ));
    assert_eq!(s.snapshot().runtime.state, RuntimeState::Unsupported);
    assert!(!dir.path().join("plugins").exists());
}
#[tokio::test]
async fn linked_or_changed_development_output_is_not_adopted() {
    #[cfg(debug_assertions)]
    {
        let dir = tempfile::tempdir().unwrap();
        let s = service(dir.path());
        let out = dir.path().join("dev");
        fs::create_dir(&out).unwrap();
        for (name, data) in [
            ("plugin.json", VALID),
            ("README.md", "doc"),
            ("LICENSE", "test"),
            ("index.js", "export default {}"),
        ] {
            fs::write(out.join(name), data).unwrap()
        }
        let Reply::Preview(pre) = s
            .dispatch(Action::Develop { path: out.clone() })
            .await
            .unwrap()
        else {
            panic!()
        };
        fs::write(out.join("index.js"), "corrupt").unwrap();
        assert!(matches!(
            s.dispatch(Action::Install {
                token: pre.token,
                enable: true
            })
            .await,
            Err(Error::Integrity)
        ));
        assert!(s.snapshot().plugins.is_empty());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&out, dir.path().join("alias")).unwrap();
            assert!(s
                .dispatch(Action::Develop {
                    path: dir.path().join("alias")
                })
                .await
                .is_err());
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn locked_private_data_keeps_purge_retryable_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("probe.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let id = install(&s, &path, true).await;
    let root = dir.path().join("plugins/preview");
    let pkg = &s.snapshot().plugins[&id].package;
    package::save(
        &root,
        pkg,
        &Policy::default(),
        &Map::from([("runs".into(), json!(1))]),
    )
    .unwrap();
    let lock = deny_delete(&package::path(&root, pkg).join("data.json"));
    let purge = || Action::Remove {
        id: id.clone(),
        purge: true,
    };
    assert!(matches!(s.dispatch(purge()).await, Err(Error::Io)));
    drop(lock);
    let fresh = service(dir.path());
    assert!(fresh.snapshot().plugins[&id].purge_pending);
    assert!(!fresh.snapshot().plugins[&id].enabled);
    assert!(matches!(
        fresh
            .dispatch(Action::Enable {
                id: id.clone(),
                enabled: true
            })
            .await,
        Err(Error::Storage)
    ));
    assert!(matches!(
        fresh.dispatch(Action::Preview { path: path.clone() }).await,
        Err(Error::Storage)
    ));
    fresh.dispatch(purge()).await.unwrap();
    install(&fresh, &path, true).await;
    assert!(package::storage(&root, pkg, &Policy::default())
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn unreadable_registry_cannot_be_replaced_by_a_partial_install() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("plugins/preview");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("registry.json");
    fs::write(&file, b"truncated").unwrap();
    let path = dir.path().join("probe.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let s = service(dir.path());
    assert!(s.snapshot().storage_error);
    let token = preview(&s, &path).await.token;
    assert!(matches!(
        s.dispatch(Action::Install {
            token,
            enable: true
        })
        .await,
        Err(Error::Io)
    ));
    s.session_changed();
    assert_eq!(fs::read(file).unwrap(), b"truncated");
}

#[tokio::test]
async fn retained_settings_are_previewed_and_rechecked() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("probe.zip");
    let m = VALID.replace(
        r#""settings": []"#,
        r#""settings":[{"id":"route","kind":"text","title":"Route","default":"A"}]"#,
    );
    fs::write(&path, zip(&m)).unwrap();
    let id = install(&s, &path, true).await;
    s.dispatch(Action::Configure {
        id: id.clone(),
        settings: Map::from([("route".into(), "B".into())]),
    })
    .await
    .unwrap();
    s.dispatch(Action::Remove { id, purge: false })
        .await
        .unwrap();
    let p = preview(&s, &path).await;
    assert_eq!(p.settings["route"], "B");
    let folder = package::path(&dir.path().join("plugins/preview"), &p.package);
    fs::write(folder.join("settings.json"), br#"{"route":"C"}"#).unwrap();
    assert!(matches!(
        s.dispatch(Action::Install {
            token: p.token,
            enable: true
        })
        .await,
        Err(Error::Stale)
    ));
}

#[cfg(windows)]
#[tokio::test]
async fn long_windows_paths_support_install_upgrade_and_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("路径 测试".repeat(24));
    let s = service(&home);
    let path = dir.path().join("plugin.zip");
    fs::write(&path, zip(VALID)).unwrap();
    let id = install(&s, &path, true).await;
    let root = home.join("plugins/preview");
    assert!(
        package::version(&root, &s.snapshot().plugins[&id].package)
            .to_string_lossy()
            .encode_utf16()
            .count()
            > 260
    );
    fs::write(&path, zip(&VALID.replace("1.0.0", "1.1.0"))).unwrap();
    install(&s, &path, true).await;
    s.dispatch(Action::Rollback { id: id.clone() })
        .await
        .unwrap();
    assert_eq!(
        service(&home).snapshot().plugins[&id]
            .package
            .manifest
            .version,
        "1.0.0"
    );
}

#[test]
fn author_and_host_reject_the_same_incompatible_combinations() {
    let rows: Vec<(String, String, Value)> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/plugins/invalid-combinations.json"
    ))
    .unwrap();
    for (name, path, change) in rows {
        let source = match name.as_str() {
            "valid" => VALID,
            "content-v2" => CONTENT_V2,
            "selection-v2" => SELECTION_V2,
            _ => panic!("unknown fixture"),
        };
        let mut row: Value = serde_json::from_str(source).unwrap();
        if !path[1..].contains('/') {
            row[&path[1..]] = change;
        } else {
            *row.pointer_mut(&path).unwrap() = change;
        }
        assert!(Manifest::parse(&encode(&row)).is_err(), "{name} {path}");
    }
}

#[test]
fn v1_https_disclosure_needs_a_valid_destination_and_has_real_capabilities() {
    let mut m: Value = serde_json::from_str(VALID).unwrap();
    m["purpose"] = json!("Send text");
    m["permissions"]["network"] = json!(["https://:bad"]);
    assert!(Manifest::parse(&encode(&m)).is_err());
    m["permissions"]["network"] = json!(["https://example.org"]);
    let v1 = Manifest::parse(&encode(&m)).unwrap();
    assert_eq!(
        v1.capabilities().into_iter().collect::<Vec<_>>(),
        [
            "content.readme",
            "network.https",
            "result.markdown",
            "result.text"
        ]
    );
}

#[test]
fn display_includes_v1_derived_capabilities_without_changing_stored_scopes() {
    let mut manifest: Value = serde_json::from_str(VALID).unwrap();
    manifest["purpose"] = json!("Remote");
    manifest["permissions"]["network"] = json!(["https://example.org"]);
    manifest["settings"] = json!([{"id":"route","title":"Route","kind":"dynamic"}]);
    let p = package::inspect(
        &zip(&manifest.to_string()),
        Source::Local,
        &Policy::default(),
    )
    .unwrap();
    assert_eq!(
        json!(p)["capabilities"],
        json!([
            "content.readme",
            "network.https",
            "result.markdown",
            "result.text",
            "settings.dynamic"
        ])
    );
    assert!(p.manifest.requires.is_empty());
}

#[test]
fn localized_v2_metadata_cannot_change_saved_values() {
    let m = Manifest::parse(CONTENT_V2.as_bytes()).unwrap();
    assert_eq!(m.settings[1].default, "plain");
    assert!(!m.settings[1].valid("Plain"));
    assert_eq!(m.settings[1].option_labels["plain"].title, "纯文本");
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test]
async fn a_previously_ready_runtime_must_report_corruption_before_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let policy = Arc::new(Policy::default());
    let exe = dir
        .path()
        .join(&policy.targets["windows-x86_64"].version)
        .join("bun.exe");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, b"changed").unwrap();
    fs::write(exe.with_extension("verified"), b"").unwrap();
    let runtime = Arc::new(runtime::Runtime::new(
        dir.path().to_owned(),
        policy,
        Arc::new(|| {}),
    ));
    assert_eq!(runtime.snapshot().state, RuntimeState::Ready);
    // Downloads return Error::Download in this fixture.
    assert!(matches!(
        runtime.acquire(false, &CancellationToken::new()).await,
        Err(Error::Integrity)
    ));
    assert_eq!(runtime.snapshot().state, RuntimeState::Failed);
    assert!(runtime.snapshot().pid.is_none());
}
