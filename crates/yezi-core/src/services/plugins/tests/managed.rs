//! Run explicitly with YEZI_TEST_BUN_EXE set to the pinned release executable.
#[cfg(feature = "test-isolated-config")]
mod snapshots;
use super::*;
use std::{fs, io::Write, path::Path, time::Duration};
use tokio::time::{sleep, timeout};

const PLUGIN: &str = "fixture.core";

fn archive(path: &Path, marker: &Path) {
    let script = r#"
        export default { commands: {
            echo: ({text})=>({type:"text",content:text}),
            wait: async ({text})=>{
                await Bun.write(MARKER, "started");
                await Bun.sleep(3000);
                return {type:"text",content:text}
            }
        }}
    "#
    .replace("MARKER", &serde_json::to_string(marker).unwrap());
    let manifest = json!({
        "id":PLUGIN,"name":"Core test","version":"1.0.0","entry":"index.js","api":1,
        "permissions":{"content":["readme"],"network":[]},
        "commands":[
            {"id":"echo","location":"app.readme.actions","title":"Echo"},
            {"id":"wait","location":"app.readme.actions","title":"Wait"}
        ],
        "settings":[]
    })
    .to_string();
    write_package(path, &manifest, &script);
}

fn write_package(path: &Path, manifest: &str, script: &str) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, body) in [
        ("plugin.json", manifest),
        ("index.js", script),
        ("README.md", "Local fixture"),
        ("LICENSE", "MIT"),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

async fn authorize(rt: &CoreRuntime, r: &Reference, command: &str, request: &str) -> Box<Prompt> {
    let action = Action::Authorize {
        id: PLUGIN.into(),
        command: command.into(),
        reference: r.clone(),
        request: request.into(),
        locale: "en".into(),
    };
    let Reply::Prompt(prompt) = rt.plugins.dispatch(action).await.unwrap() else {
        panic!("no prompt")
    };
    prompt
}

async fn started(marker: &Path) {
    timeout(Duration::from_secs(5), async {
        while !marker.exists() {
            sleep(Duration::from_millis(10)).await
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated YEZI_TEST_BUN_EXE fixture from the pinned release"]
async fn core_delivery_and_401_while_worker_running() {
    let path = std::env::var_os("YEZI_TEST_BUN_EXE").expect("YEZI_TEST_BUN_EXE");
    let pinned = crate::config::ProjectConfig::default().plugins;
    let build = &pinned["windows-x86_64"];
    assert_eq!(
        crate::sha256_digest_hex(&fs::read(&path).unwrap()),
        build["binary"].as_str().unwrap()
    );
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let runtime_dir = dir
        .path()
        .join("plugins")
        .join(rt.channel.as_str())
        .join("runtime")
        .join(build["version"].as_str().unwrap());
    fs::create_dir_all(&runtime_dir).unwrap();
    fs::copy(path, runtime_dir.join("bun.exe")).unwrap();
    rt.scope(async {
        let network = yezi_net::client_registry::current();
        let proxy = yezi_net::proxy::current_proxy_snapshot();
        network.install_download_fixture(
            &proxy,
            &[],
            reqwest::Client::builder()
                .proxy(reqwest::Proxy::all("http://127.0.0.1:1").unwrap())
                .build()
                .unwrap(),
        );
    })
    .await;
    let marker = dir.path().join("started.txt");
    let path = dir.path().join("package.zip");
    archive(&path, &marker);
    let user = crate::oauth::OAuthUser {
        login: "Acme".into(),
        avatar_url: String::new(),
        has_list_scope: true,
        has_org_scope: true,
        is_expired: false,
    };
    crate::services::oauth::store_oauth_login(&rt.state, "synthetic", Some(&user)).unwrap();
    let r = readme(&rt);
    public(&rt, ID);
    let Reply::Preview(preview) = rt.plugins.dispatch(Action::Preview { path }).await.unwrap()
    else {
        panic!("no preview")
    };
    rt.plugins
        .dispatch(Action::Install {
            token: preview.token,
            enable: true,
        })
        .await
        .unwrap();
    let prompt = authorize(&rt, &r, "echo", "first").await;
    assert!(!prompt.granted);
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
    let Reply::Output(value) = rt
        .plugins
        .dispatch(Action::Run {
            permit: prompt.permit.clone(),
            access: Access::Always,
        })
        .await
        .unwrap()
    else {
        panic!("no output")
    };
    assert_eq!(value["content"], ORIGINAL);
    assert!(matches!(
        rt.plugins
            .dispatch(Action::Run {
                permit: prompt.permit,
                access: Access::Once
            })
            .await,
        Err(Error::Expired)
    ));
    let prompt = authorize(&rt, &r, "echo", "second").await;
    assert!(prompt.granted);
    let wait = authorize(&rt, &r, "wait", "visibility").await;
    let plugins = rt.plugins.clone();
    let stale = tokio::spawn(async move {
        plugins
            .dispatch(Action::Run {
                permit: wait.permit,
                access: Access::Once,
            })
            .await
    });
    started(&marker).await;
    metadata(
        &rt,
        ID,
        r#"{"full_name":"acme/widget","private":true}"#,
        crate::now_secs(),
    );
    assert!(matches!(stale.await.unwrap(), Err(Error::Denied)));
    public(&rt, ID);
    fs::remove_file(&marker).unwrap();
    let wait = authorize(&rt, &r, "wait", "waiting").await;
    assert!(!wait.granted);
    let plugins = rt.plugins.clone();
    let running = tokio::spawn(async move {
        plugins
            .dispatch(Action::Run {
                permit: wait.permit,
                access: Access::Session,
            })
            .await
    });
    started(&marker).await;
    let mut rx = rt.events.subscribe();
    rt.notify_auth_expired();
    timeout(Duration::from_secs(5), async {
        loop {
            if matches!(rx.recv().await.unwrap(), CoreEvent::OAuthExpired) {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(running.await.unwrap().is_err());
    assert!(rt
        .plugins
        .dispatch(Action::Run {
            permit: prompt.permit,
            access: Access::Once
        })
        .await
        .is_err());
    let snap = rt.plugins.snapshot();
    assert!(snap.plugins[PLUGIN].grants.is_empty());
    let serialized = serde_json::to_string(&snap).unwrap();
    assert!(!serialized.contains(ORIGINAL) && !serialized.contains("synthetic"));
    assert!(rt.shutdown().await);
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
}

#[cfg(feature = "test-isolated-config")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires isolated YEZI_TEST_BUN_EXE fixture from the pinned release"]
async fn catalog_requests_references_and_results_stay_out_of_durable_surfaces() {
    const SEARCH: &str = "local-search-marker-184";
    const REQUEST: &str = "command-request-marker-219";
    const OUTPUT: &str = "synthetic-output-marker-353";
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    fixtures::seed_catalog(&rt, "build/one");
    fixtures::provision_runtime(&rt);
    let path = dir.path().join("group.zip");
    write_package(
        &path,
        include_str!("../../../../../../tests/fixtures/plugins/licenses-v2.json"),
        &format!(
            r#"export default {{commands:{{group:()=>({{type:'text',content:'{OUTPUT}'}})}}}}"#
        ),
    );
    let mut events = rt.events.subscribe();
    let Reply::Preview(pre) = rt.plugins.dispatch(Action::Preview { path }).await.unwrap() else {
        panic!()
    };
    rt.plugins
        .dispatch(Action::Install {
            token: pre.token,
            enable: true,
        })
        .await
        .unwrap();
    let current = "sample/one".to_owned();
    let history = || {
        let db = rt.state.db().unwrap();
        (
            db.get_search_history().unwrap(),
            db.get_recently_viewed_entries(50).unwrap(),
        )
    };
    let previous = history();
    rt.plugins
        .dispatch(Action::Catalog {
            current: current.clone(),
            query: SEARCH.into(),
            page: 0,
        })
        .await
        .unwrap();
    let Reply::Prompt(prompt) = rt
        .plugins
        .dispatch(Action::Select {
            id: pre.id,
            command: "group".into(),
            items: vec![current.clone(), "sample/two".into()],
            current,
            locale: "en".into(),
            request: REQUEST.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let Reply::Selection(result) = rt
        .plugins
        .dispatch(Action::Run {
            permit: prompt.permit.clone(),
            access: Access::Once,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(result.output["content"], OUTPUT);
    rt.plugins
        .dispatch(Action::Inspect {
            request: REQUEST.into(),
            receipt: result.receipt.clone(),
            reference: Some(prompt.selection[1].reference.clone()),
        })
        .await
        .unwrap();
    rt.plugins
        .dispatch(Action::Cancel {
            request: REQUEST.into(),
        })
        .await
        .unwrap();
    assert_eq!(history(), previous);
    let (backup, cache) = {
        let db = rt.state.db().unwrap();
        (
            crate::userdata::build_backup(&db, vec![]).unwrap().json,
            db.latest_release_payloads("build/one").unwrap(),
        )
    };
    let snapshot = rt.plugins.snapshot();
    assert!(!snapshot.diagnostics.is_empty());
    let mut revisions = 0;
    while let Ok(e) = events.try_recv() {
        assert!(matches!(e, CoreEvent::PluginsChanged(_)));
        revisions += 1;
    }
    assert!(revisions > 0);
    let surfaces = serde_json::to_string(&(snapshot, backup, cache)).unwrap();
    for marker in [
        SEARCH,
        REQUEST,
        OUTPUT,
        &prompt.permit,
        &prompt.selection[0].reference,
        &prompt.selection[1].reference,
        &result.receipt,
    ] {
        assert!(!surfaces.contains(marker));
    }
    assert!(rt.shutdown().await);
}
