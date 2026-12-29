use super::*;

async fn prepare(s: &Plugins, id: &str, request: &str) -> Action {
    let mut action = select(id, request);
    if let Action::Select { locale, .. } = &mut action {
        *locale = request.to_string();
    }
    let Reply::Prompt(prompt) = s.dispatch(action).await.unwrap() else {
        panic!()
    };
    Action::Run {
        permit: prompt.permit,
        access: Access::Once,
    }
}

async fn until(path: &Path) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !path.is_file() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned Bun executable"]
async fn catalog_cancellation_covers_module_load_queue_running_and_late_delivery() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let source = Arc::new(Catalog::default());
    let s = selection_service(dir.path(), source.clone());
    let script = r#"
        const dir=ROOT
        if (!(await Bun.file(dir+"/loading").exists())){
            await Bun.write(dir+"/loading","loading")
            await Bun.sleep(600)
        }
        export default {commands:{async compare({input,locale,signal}){
            await Bun.write(dir+"/"+locale,"entered")
            if (locale==="late") await Bun.sleep(250)
            if (locale.startsWith("hold")) await Bun.sleep(3000)
            signal.throwIfAborted()
            return {type:"table",columns:[{key:"license",title:"License"}],
                rows:input.items.map(row=>({ref:row.ref,cells:{license:row.license}}))}
        }}}
    "#
    .replace("ROOT", &serde_json::to_string(dir.path()).unwrap());
    let path = dir.path().join("catalog.zip");
    fs::write(&path, package(SELECTION_V2, &script, None)).unwrap();
    let id = install(&s, &path, true).await;
    let loading = prepare(&s, &id, "first").await;
    let (value, ()) = tokio::join!(s.dispatch(loading), async {
        until(&dir.path().join("loading")).await;
        s.dispatch(Action::Cancel {
            request: "first".into(),
        })
        .await
        .unwrap();
    });
    assert!(value.is_err());
    assert!(!dir.path().join("first").exists());

    for mode in ["hold-revoke", "hold-session", "hold-edit"] {
        let first = prepare(&s, &id, mode).await;
        let pending = prepare(&s, &id, "queued").await;
        let (first, ()) = tokio::join!(s.dispatch(first), async {
            until(&dir.path().join(mode)).await;
            let (queued, ()) = tokio::join!(biased;s.dispatch(pending),async{
                tokio::task::yield_now().await;
                match mode{
                    "hold-revoke"=>{s.dispatch(Action::Revoke{id:id.clone()}).await.unwrap();},
                    "hold-session"=>s.session_changed(),
                    _=>for request in ["queued",mode]{
                        s.dispatch(Action::Cancel{request:request.into()}).await.unwrap();
                    }
                }
            });
            assert!(queued.is_err());
        });
        assert!(first.is_err());
        assert!(!dir.path().join("queued").exists());
        assert!(s.snapshot().plugins[&id].paused.is_none());
    }
    let late = prepare(&s, &id, "late").await;
    let (value, ()) = tokio::join!(s.dispatch(late), async {
        until(&dir.path().join("late")).await;
        source.0.store(true, std::sync::atomic::Ordering::Release);
    });
    assert!(matches!(value, Err(Error::Stale)));
    let public = serde_json::to_string(&s.snapshot()).unwrap();
    assert!(!public.contains("FIRST") && !public.contains("SECOND") && !public.contains("a/first"));
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned Bun executable"]
async fn catalog_result_times_out_without_authorizing_new_work() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = Plugins::new(
        dir.path().into(),
        "preview",
        dir.path().join("bundled"),
        Policy {
            permit_seconds: 1,
            ..Default::default()
        },
        Arc::new(Catalog::default()),
        Arc::new(Fake),
    );
    let path = dir.path().join("catalog.zip");
    let manifest = include_str!("../../../../../tests/fixtures/plugins/licenses-v2.json");
    let js = r#"export default {commands:{group:()=>({type:"text",content:"MIT"})}}"#;
    fs::write(&path, package(manifest, js, None)).unwrap();
    let id = install(&s, &path, true).await;
    let mut action = select(&id, "one");
    if let Action::Select { command, .. } = &mut action {
        *command = "group".into();
    }
    let Reply::Prompt(p) = s.dispatch(action).await.unwrap() else {
        panic!()
    };
    let Reply::Selection(output) = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    let inspect = || Action::Inspect {
        receipt: output.receipt.clone(),
        request: "one".into(),
        reference: None,
    };
    assert!(s.dispatch(inspect()).await.is_ok());
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(matches!(s.dispatch(inspect()).await, Err(Error::Expired)));
    assert!(s.snapshot().plugins[&id].grants.is_empty());
    s.shutdown().await;
}
