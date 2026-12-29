use super::*;
use crate::tests::permissions::{configure, options, provision, Catalog};

fn prepare(market: &Market) {
    provision(&market.dir.path().join("client"));
}
async fn marker(path: &Path) {
    tokio::time::timeout(Duration::from_secs(8), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}
async fn run(s: &Plugins, id: &str, request: &str) -> Result<Reply> {
    let p = prompt(s, id, request).await;
    s.dispatch(Action::Run {
        permit: p.permit,
        access: Access::Always,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn revocation_during_command_clears_saved_consent_and_keeps_unrelated_workers_alive() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    prepare(&market);
    let path = market.dir.path().join("receiving");
    let script = r#"
        let n=0
        export default {commands:{async echo({text}){
            if (n++>0) {
                await Bun.write(PATH,"entered")
                await Bun.sleep(10000)
            }
            return {type:"text",content:text}
        }}}
    "#
    .replace("PATH", &serde_json::to_string(&path).unwrap());
    market.submit(echo(), &package(&echo().to_string(), &script, None));
    let s = server.open(&market, "preview");
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    let other = "example.other";
    let zip_path = market.dir.path().join("other.zip");
    fs::write(
        &zip_path,
        package(
            &VALID.replace(ECHO, other),
            "let n=0;export default {commands:{echo:()=>({type:'text',content:String(++n)})}}",
            None,
        ),
    )
    .unwrap();
    install(&s, &zip_path, true).await;
    run(&s, other, "first-other").await.unwrap();
    let Reply::Output(first) = run(&s, ECHO, "first").await.unwrap() else {
        panic!()
    };
    assert_eq!(first["content"], BODY);
    let pid = s.snapshot().runtime.pid.unwrap();
    let p = prompt(&s, ECHO, "second").await;
    assert!(p.granted);
    market.doc["sequence"] = json!(2);
    market.doc["revocations"] = json!([{"scope":"publisher","publisher":"Example"}]);
    let (cancelled, ()) = tokio::join!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        }),
        async {
            marker(&path).await;
            sync(&server, &s, &market).await;
        }
    );
    assert!(matches!(cancelled, Err(Error::Cancelled | Error::Revoked)));
    assert!(s.snapshot().plugins[ECHO].grants.is_empty());
    let Reply::Output(value) = run(&s, other, "second-other").await.unwrap() else {
        panic!()
    };
    assert_eq!(value["content"], "2");
    assert_eq!(s.snapshot().runtime.pid, Some(pid));
    println!("Market revoke kept host {pid} and the other Worker");
    s.shutdown().await;
    let s = server.open(&market, "preview");
    assert!(s.snapshot().plugins[ECHO].grants.is_empty());
    assert!(prompt(&s, other, "other-survives").await.granted);
    assert!(matches!(
        s.dispatch(authorize(ECHO, "cannot-run")).await,
        Err(Error::Revoked)
    ));
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn a_market_revocation_cancels_a_local_options_read_or_preflight_before_delivery() {
    for phase in ["options", "preflight"] {
        let mut market = Market::new();
        let server = Server::start(&mut market).await;
        prepare(&market);
        let s = server.open(&market, "preview");
        let dir = market.dir.path();
        let script=r#"
            const root=ROOT;
            async function wait(ctx) {
                if ("text" in ctx || "input" in ctx || "source" in ctx) throw Error();
                await Bun.write(root+"/entered","entered")
                await Bun.sleep(10000)
            }
            export default {
                options:{async route(ctx){ await wait(ctx); return [{value:"ok",label:"OK"}] }},
                async preflight(ctx){await wait(ctx);return "ready"},
                commands:{async echo(){await Bun.write(root+"/delivered","unexpected"); return {type:"text",content:"bad"}},changes(){}}
            }
        "#.replace("ROOT",&serde_json::to_string(dir).unwrap());
        let zip_path = dir.join("local.zip");
        fs::write(&zip_path, package(CONTENT_V2, &script, None)).unwrap();
        let id = install(&s, &zip_path, true).await;
        let action = if phase == "options" {
            options(&id)
        } else {
            configure(&s, &id, "ok").await;
            let prompt = prompt(&s, &id, "preflight").await;
            Action::Run {
                permit: prompt.permit,
                access: Access::Always,
            }
        };
        market.doc["revocations"] = json!([{"scope":"id","id":id}]);
        let (result, ()) = tokio::join!(s.dispatch(action), async {
            marker(&dir.join("entered")).await;
            sync(&server, &s, &market).await;
        });
        assert!(matches!(result, Err(Error::Cancelled | Error::Revoked)));
        assert!(!dir.join("delivered").exists());
        assert!(s.snapshot().plugins[&id].grants.is_empty());
        assert!(matches!(
            s.dispatch(options(&id)).await,
            Err(Error::Revoked)
        ));
        s.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn revocation_invalidates_returned_selection_references_and_a_second_queued_delivery() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    prepare(&market);
    let s = server.service(&market, "preview", Arc::new(Catalog::default()));
    let path = market.dir.path().join("second");
    let script = r#"
        let n=0
        export default {commands:{async compare({input}){
            if (++n===2){
                await Bun.write(PATH,"second")
                await Bun.sleep(10000)
            }
            return {type:"table",columns:[{key:"license",title:"License"}],
                rows:input.items.map(x=>({ref:x.ref,cells:{license:x.license}}))}
        }}}
    "#
    .replace("PATH", &serde_json::to_string(&path).unwrap());
    market.submit(compare(), &package(SELECTION_V2, &script, None));
    let id = "example.compare";
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, id).await)
        .await
        .unwrap();
    let grant = |request: &str| Action::Select {
        id: id.into(),
        command: "compare".into(),
        current: "a/first".into(),
        items: vec!["a/first".into(), "b/second".into()],
        request: request.into(),
        locale: "en-US".into(),
    };
    let Reply::Prompt(first) = s.dispatch(grant("first")).await.unwrap() else {
        panic!()
    };
    let run = |permit| Action::Run {
        permit,
        access: Access::Once,
    };
    let Reply::Selection(result) = s.dispatch(run(first.permit)).await.unwrap() else {
        panic!()
    };
    let inspect = |child: bool| Action::Inspect {
        request: "first".into(),
        receipt: result.receipt.clone(),
        reference: child.then(|| first.selection[0].reference.clone()),
    };
    assert!(s.dispatch(inspect(true)).await.is_ok());
    let Reply::Prompt(second) = s.dispatch(grant("second")).await.unwrap() else {
        panic!()
    };
    let Reply::Prompt(third) = s.dispatch(grant("queued")).await.unwrap() else {
        panic!()
    };
    market.doc["sequence"] = json!(2);
    market.doc["revocations"] = json!([{"scope":"key","key":public(&market.author)}]);
    let (delivery, queued) = tokio::join!(s.dispatch(run(second.permit)), async {
        marker(&path).await;
        let (queued, ()) =
            tokio::join!(biased;s.dispatch(run(third.permit)),sync(&server,&s,&market));
        queued
    });
    assert!(delivery.is_err() && queued.is_err());
    assert!(matches!(
        s.dispatch(inspect(false)).await,
        Err(Error::Expired)
    ));
    assert!(matches!(
        s.dispatch(inspect(true)).await,
        Err(Error::Expired)
    ));
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn an_explicit_rollback_recovers_a_failed_market_module_without_its_old_grant() {
    let mut market = Market::new();
    let server = Server::start(&mut market).await;
    prepare(&market);
    market.publish(echo());
    let s = server.open(&market, "preview");
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    run(&s, ECHO, "initial").await.unwrap();
    let mut next = echo();
    next["version"] = json!("1.2.0");
    market.doc["sequence"] = json!(2);
    market.submit(
        next.clone(),
        &package(
            &next.to_string(),
            "export default {commands:{wrong:()=>0}}",
            None,
        ),
    );
    sync(&server, &s, &market).await;
    commit(&s, fetch(&server, &s, &market, ECHO).await)
        .await
        .unwrap();
    let p = prompt(&s, ECHO, "bad-module").await;
    assert!(!p.granted);
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Load)
    ));
    assert_eq!(s.snapshot().plugins[ECHO].paused.as_deref(), Some("Load"));
    s.dispatch(Action::Rollback { id: ECHO.into() })
        .await
        .unwrap();
    let p = prompt(&s, ECHO, "recover").await;
    assert!(!p.granted);
    s.dispatch(Action::Run {
        permit: p.permit,
        access: Access::Once,
    })
    .await
    .unwrap();
    s.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn key_revocations_and_signing_proofs_follow_local_packages_between_trusted_origins() {
    for reverse in [false, true] {
        let mut market = Market::new();
        let first = Server::start(&mut market).await;
        prepare(&market);
        let bytes = package(
            &echo().to_string(),
            r#"export default {commands:{echo({text}){return {type:"text",content:text}}}}"#,
            None,
        );
        let path = market.dir.path().join("reviewed.zip");
        fs::write(&path, &bytes).unwrap();
        let rule = json!([{"scope":"key","key":public(&market.author)}]);
        if reverse {
            market.doc["revocations"] = rule.clone();
        } else {
            market.submit(echo(), &bytes);
        }
        let s = first.open(&market, "preview");
        sync(&first, &s, &market).await;
        install(&s, &path, true).await;
        run(&s, ECHO, "consent").await.unwrap();
        assert_eq!(s.snapshot().plugins[ECHO].grants.len(), 1);
        s.shutdown().await;
        drop(s);
        let second = Server::start(&mut market).await;
        if reverse {
            market.doc["revocations"] = json!([]);
            market.submit(echo(), &bytes);
        } else {
            market.doc["packages"] = json!([]);
            market.doc["publishers"] = json!([]);
            market.doc["revocations"] = rule;
        }
        let s = second.open(&market, "preview");
        let permit = prompt(&s, ECHO, "queued").await;
        assert!(permit.granted);
        sync(&second, &s, &market).await;
        assert!(s.snapshot().plugins[ECHO].grants.is_empty());
        assert!(!s.snapshot().plugins[ECHO].enabled);
        assert!(s
            .dispatch(Action::Run {
                permit: permit.permit,
                access: Access::Once
            })
            .await
            .is_err());
        s.shutdown().await;
        drop(s);
        for server in [&first, &second] {
            let s = server.open(&market, "preview");
            assert_eq!(s.snapshot().market.installed[ECHO].reason, Error::Revoked);
            assert!(s.snapshot().plugins[ECHO].grants.is_empty());
            assert!(matches!(
                s.dispatch(Action::Preview { path: path.clone() }).await,
                Err(Error::Revoked)
            ));
        }
    }
}
