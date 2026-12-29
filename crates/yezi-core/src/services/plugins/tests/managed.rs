//! Run explicitly with YEZI_TEST_BUN_EXE set to the pinned release executable.
use super::*;
use std::{fs, io::Write, path::Path, time::Duration};
use tokio::time::{sleep, timeout};

const PLUGIN: &str = "fixture.core";

fn archive(path: &Path, marker: &Path) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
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
    for (name, body) in [
        ("plugin.json", manifest.as_str()),
        ("index.js", script.as_str()),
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
