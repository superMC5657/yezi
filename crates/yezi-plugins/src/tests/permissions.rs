use super::*;

fn authorize(id: &str, request: &str) -> Action {
    Action::Authorize {
        id: id.into(),
        command: "echo".into(),
        reference: reference(),
        request: request.into(),
        locale: "zh-CN".into(),
    }
}

#[tokio::test]
async fn missing_required_route_blocks_before_bun_and_failed_checks_never_grant() {
    let dir = tempfile::tempdir().unwrap();
    let s = service(dir.path());
    let path = dir.path().join("content.zip");
    fs::write(&path, zip(CONTENT_V2)).unwrap();
    let id = install(&s, &path, true).await;
    assert!(matches!(
        s.dispatch(authorize(&id, "missing")).await,
        Err(Error::ConfigurationRequired)
    ));
    let item = &s.snapshot().plugins[&id];
    assert!(!item.settings.contains_key("route"));
    assert_eq!(item.settings["compact"], "false");
    assert!(s.snapshot().runtime.pid.is_none());
    s.dispatch(Action::Configure {
        id: id.clone(),
        settings: Map::from([("route".into(), "group/A".into())]),
    })
    .await
    .unwrap();
    let p = prompt(&s, &id, "offline").await;
    assert!(!p.granted);
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always
        })
        .await,
        Err(Error::Download | Error::Unsupported)
    ));
    assert!(!prompt(&service(dir.path()), &id, "again").await.granted);
}

#[derive(Default)]
pub(super) struct Catalog(std::sync::atomic::AtomicBool, std::sync::atomic::AtomicI64);
impl Provider for Catalog {
    fn resolve(&self, _: &Reference) -> Result<Evidence> {
        Err(Error::Denied)
    }
    fn project(&self, ids: &[String]) -> Result<SelectionEvidence> {
        let changed = self.0.load(std::sync::atomic::Ordering::Acquire);
        let date = self.1.load(std::sync::atomic::Ordering::Acquire);
        let apps = ids
            .iter()
            .map(|id| PublicApp {
                description: "Public".into(),
                description_en: None,
                published_at: (date > 0).then_some(date),
                release_id: (date > 0).then(|| "42".into()),
                id: id.clone(),
                name: id[2..].to_uppercase(),
                release_repo: if changed {
                    "other/release".into()
                } else {
                    id.clone()
                },
                license: Some("MIT".into()),
                latest_version: (date > 0).then(|| "1.0".into()),
                platforms: None,
            })
            .collect();
        Ok(SelectionEvidence {
            account: "anonymous".into(),
            session: "one".into(),
            apps,
        })
    }
}

fn selection_service(dir: &Path, catalog: Arc<Catalog>) -> Plugins {
    Plugins::new(
        dir.to_owned(),
        "preview",
        dir.join("bundled"),
        Policy::default(),
        catalog,
        Arc::new(Fake),
    )
}
fn select(id: &str, request: &str) -> Action {
    Action::Select {
        id: id.into(),
        command: "compare".into(),
        current: "a/first".into(),
        items: vec!["a/first".into(), "b/second".into()],
        request: request.into(),
        locale: "zh-CN".into(),
    }
}
#[tokio::test]
async fn selection_order_is_bound_to_a_single_use_preview_and_current_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = Arc::new(Catalog::default());
    let s = selection_service(dir.path(), catalog.clone());
    let path = dir.path().join("compare.zip");
    fs::write(&path, zip(SELECTION_V2)).unwrap();
    let id = install(&s, &path, true).await;
    let Reply::Prompt(p) = s.dispatch(select(&id, "first")).await.unwrap() else {
        panic!()
    };
    let Reply::Prompt(q) = s.dispatch(select(&id, "next")).await.unwrap() else {
        panic!()
    };
    assert_eq!(p.selection[0].name, "FIRST");
    assert_ne!(p.selection[0].reference, q.selection[0].reference);
    assert!(!p.granted);
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always
        })
        .await,
        Err(Error::Denied)
    ));
    catalog.0.store(true, std::sync::atomic::Ordering::Release);
    let run = || Action::Run {
        permit: q.permit.clone(),
        access: Access::Once,
    };
    assert!(matches!(s.dispatch(run()).await, Err(Error::Stale)));
    assert!(matches!(s.dispatch(run()).await, Err(Error::Expired)));
    assert!(s.snapshot().runtime.pid.is_none());
    let mut duplicate = select(&id, "third");
    if let Action::Select { items, .. } = &mut duplicate {
        items[1] = items[0].clone();
    }
    assert!(matches!(s.dispatch(duplicate).await, Err(Error::Denied)));
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn provision(dir: &Path) {
    let policy = Policy::default();
    let build = &policy.targets["windows-x86_64"];
    let path = dir.join("plugins/preview/runtime").join(&build.version);
    fs::create_dir_all(&path).unwrap();
    fs::copy(
        std::env::var_os("YEZI_TEST_BUN_EXE").unwrap(),
        path.join("bun.exe"),
    )
    .unwrap();
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn options(id: &str) -> Action {
    Action::Options {
        id: id.into(),
        request: nonce(),
        key: "route".into(),
        locale: "en".into(),
    }
}
#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) async fn configure(s: &Plugins, id: &str, route: &str) {
    s.dispatch(Action::Configure {
        id: id.into(),
        settings: Map::from([("route".into(), route.into())]),
    })
    .await
    .unwrap();
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn v2_options_and_checks_never_receive_content_and_share_the_command_signal() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let path = dir.path().join("content.zip");
    let marker = dir.path().join("executed");
    let script=r#"
        let checked
        function clean(ctx) {
            if ("input" in ctx || "source" in ctx || "text" in ctx || "permit" in ctx
                || typeof ctx.settings.compact !== "boolean") throw Error()
        }
        export default {
            options:{route(ctx){
                clean(ctx)
                if ("route" in ctx.settings) return []
                return [{value:"team/A",label:"Shared"},{value:"team/B",label:"Shared"},{value:"offline",label:"Offline"}]
            }},
            preflight(ctx) {
                clean(ctx)
                if (ctx.command !== "echo") throw Error()
                checked=ctx.signal
                return ctx.settings.route === "team/A" ? "ready" :
                    ctx.settings.route === "offline" ? "service_unavailable" : "configuration_required"
            },
            commands:{
                async echo(ctx) {
                    await Bun.write(MARKER,"called")
                    if (ctx.signal !== checked || ctx.input.kind !== "content.readme" ||
                        "text" in ctx || ctx.input.source.repo !== "example/public") throw Error()
                    return {type:"text",content:ctx.input.text}
                },
                changes(){ throw Error() }
            }
        }"#.replace("MARKER",&serde_json::to_string(&marker).unwrap());
    fs::write(&path, package(CONTENT_V2, &script, None)).unwrap();
    let id = install(&s, &path, true).await;
    let Reply::Output(values) = s.dispatch(options(&id)).await.unwrap() else {
        panic!()
    };
    assert_eq!(values[1]["value"], "team/B");
    assert!(!s.snapshot().plugins[&id].settings.contains_key("route"));
    for (route, error) in [
        ("offline", Error::ServiceUnavailable),
        ("removed", Error::ConfigurationRequired),
    ] {
        configure(&s, &id, route).await;
        let p = prompt(&s, &id, "request").await;
        assert!(
            matches!(s.dispatch(Action::Run{permit:p.permit,access:Access::Always}).await,Err(e) if e==error)
        );
        assert!(!marker.exists());
        assert!(s.snapshot().plugins[&id].grants.is_empty());
    }
    assert!(matches!(
        s.dispatch(authorize(&id, "known")).await,
        Err(Error::ConfigurationRequired)
    ));
    configure(&s, &id, "team/A").await;
    let p = prompt(&s, &id, "works").await;
    let Reply::Output(value) = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(value, json!({"type":"text","content":BODY}));
    assert!(prompt(&s, &id, "remembered").await.granted);
    assert!(matches!(s.dispatch(options(&id)).await,Ok(Reply::Output(v)) if v==json!([])));
    assert!(matches!(
        s.dispatch(authorize(&id, "gone")).await,
        Err(Error::ConfigurationRequired)
    ));
    assert!(s.snapshot().plugins[&id].grants.is_empty());
    assert_eq!(s.snapshot().plugins[&id].settings["route"], "team/A");
    assert!(matches!(
        s.dispatch(Action::Configure {
            id: id.clone(),
            settings: Map::from([
                ("route".into(), "team/A".into()),
                ("compact".into(), "true".into())
            ])
        })
        .await,
        Err(Error::ConfigurationRequired)
    ));
    assert!(matches!(
        s.dispatch(authorize(&id, "still_gone")).await,
        Err(Error::ConfigurationRequired)
    ));
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn v2_table_names_and_order_are_owned_by_the_host() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = selection_service(dir.path(), Arc::new(Catalog::default()));
    let path = dir.path().join("table.zip");
    let script = r#"
        export default {commands:{compare({input,locale,...rest}){
            if ("text" in rest || "source" in rest || input.items[0].latestVersion !== null ||
                input.items[0].license !== "MIT" || input.items[1].platforms !== null ||
                input.items.some(i => "id" in i || "repo" in i)) throw Error()
            const columns=[{key:"license",title:"License"}]
            const rows=input.items.map(i=>({ref:i.ref,cells:{license:i.license}})).reverse()
            switch(locale) {
                case "missing": rows.pop(); break
                case "unknown": rows[0].ref="untrusted"; break
                case "repeated": rows[1].ref=rows[0].ref; break
                case "extra": rows[1].cells.name="forged"; break
                case "column": columns.push(columns[0]); break
                case "title": columns[0].title="汉".repeat(22); break
                case "oversize": rows[0].cells.license="a".repeat(1025); break
                case "control": rows[0].url="https://example.invalid"; break
                case "wrong": return {type:"text",content:"wrong"}
                case "unsafe": rows[0].cells.license="<script>code</script>"; break
            }
            return {type:"table",columns,rows}
        }}}
    "#;
    fs::write(&path, package(SELECTION_V2, script, None)).unwrap();
    let id = install(&s, &path, true).await;
    for mode in [
        "ok", "missing", "unknown", "repeated", "extra", "column", "title", "oversize", "control",
        "wrong", "unsafe",
    ] {
        let mut a = select(&id, mode);
        if let Action::Select { locale, .. } = &mut a {
            *locale = mode.into();
        }
        let Reply::Prompt(p) = s.dispatch(a).await.unwrap() else {
            panic!()
        };
        let output = s
            .dispatch(Action::Run {
                permit: p.permit,
                access: Access::Once,
            })
            .await;
        match mode {
            "ok" | "unsafe" => {
                let Reply::Selection(CatalogResult { output: table, .. }) = output.unwrap() else {
                    panic!()
                };
                assert_eq!(table["rows"][0]["name"], "FIRST");
                assert_eq!(table["rows"][1]["ref"], p.selection[1].reference);
                if mode == "unsafe" {
                    assert_eq!(
                        table["rows"][1]["cells"]["license"],
                        "<script>code</script>"
                    );
                }
            }
            _ => assert!(
                matches!(output, Err(Error::Protocol | Error::Limit)),
                "{mode}"
            ),
        }
    }
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn checks_use_one_budget_and_cancellation_loses_no_data() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = Plugins::new(
        dir.path().to_owned(),
        "preview",
        dir.path().join("bundled"),
        Policy {
            timeout_ms: 800,
            ..Default::default()
        },
        Arc::new(Fake),
        Arc::new(Fake),
    );
    let path = dir.path().join("timed.zip");
    let checked = dir.path().join("checking");
    let sent = dir.path().join("sent");
    let script = r#"
        export default {
          options:{route(){return [{value:"A",label:"A"},{value:"A",label:"B"}]}},
          async preflight({command,settings}) {
            await Bun.write(CHECK,"started")
            await Bun.sleep(settings.route==="slow" ? 500 : 5000)
            return "ready"
          },
          commands:{
            async echo({input}) {
              await Bun.write(SENT,"sent")
              await Bun.sleep(500)
              return {type:"text",content:input.text}
            }, changes(){ throw Error() }
          }
        }"#
    .replace("CHECK", &serde_json::to_string(&checked).unwrap())
    .replace("SENT", &serde_json::to_string(&sent).unwrap());
    fs::write(&path, package(CONTENT_V2, &script, None)).unwrap();
    let id = install(&s, &path, true).await;
    assert!(matches!(
        s.dispatch(options(&id)).await,
        Err(Error::Protocol)
    ));
    configure(&s, &id, "wait").await;
    let p = prompt(&s, &id, "cancelcheck").await;
    let (reply, _) = tokio::join!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always
        }),
        async {
            tokio::time::timeout(Duration::from_secs(2), async {
                while !checked.is_file() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            s.dispatch(Action::Cancel {
                request: "cancelcheck".into(),
            })
            .await
            .unwrap();
        }
    );
    assert!(matches!(reply, Err(Error::Cancelled)));
    assert!(!sent.exists());
    assert!(s.snapshot().plugins[&id].grants.is_empty());
    configure(&s, &id, "slow").await;
    let p = prompt(&s, &id, "timed").await;
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Timeout)
    ));
    assert!(sent.exists());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the fixed-client v2 fixture generated after compilation"]
async fn fixed_api_selection_package() {
    let root = PathBuf::from(
        std::env::var_os("YEZI_TEST_V2").expect("run scripts/test-windows-plugin-runtime.ps1"),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = root.join("selection.zip");
    let missing_provider = service(&dir.path().join("no-provider"));
    let key = install(&missing_provider, &path, true).await;
    assert!(matches!(
        missing_provider.dispatch(select(&key, "no-provider")).await,
        Err(Error::UnsupportedCapability)
    ));
    assert!(missing_provider.snapshot().runtime.pid.is_none());
    missing_provider.shutdown().await;
    provision(dir.path());
    let s = selection_service(dir.path(), Arc::new(Catalog::default()));
    let id = install(&s, &path, true).await;
    let Reply::Prompt(p) = s.dispatch(select(&id, "table")).await.unwrap() else {
        panic!()
    };
    let Reply::Selection(CatalogResult { output: value, .. }) = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(value["rows"][0]["name"], "FIRST");
    assert_eq!(value["rows"][1]["cells"]["license"], "MIT");
    println!(
        "Synthetic selection {id}, PID {:?}",
        s.snapshot().runtime.pid
    );
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the pinned Bun executable"]
async fn unavailable_retains_v1_fault_semantics_and_is_retryable_in_v2() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let path = dir.path().join("errors.zip");
    let legacy = r#"let requests = 0; export default {commands:{echo(){throw {code:requests++?"unavailable":"invalid_input"}}}}"#;
    fs::write(&path, package(VALID, legacy, None)).unwrap();
    let id = install(&s, &path, true).await;
    let p = prompt(&s, &id, "old-input").await;
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::InvalidSetting)
    ));
    assert!(s.snapshot().plugins[&id].paused.is_none());
    let p = prompt(&s, &id, "old").await;
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Execution)
    ));
    assert!(s.snapshot().plugins[&id].paused.is_some());
    let v2 = r#"export default {commands:{echo({settings}){throw {code:settings.route==="input"?"invalid_input":"unavailable"}},changes(){}},
        options:{route(){return []}},preflight(){return "ready"}}"#;
    fs::write(&path, package(CONTENT_V2, v2, None)).unwrap();
    let id = install(&s, &path, true).await;
    configure(&s, &id, "x").await;
    let p = prompt(&s, &id, "new").await;
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::ServiceUnavailable)
    ));
    assert!(s.snapshot().plugins[&id].paused.is_none());
    configure(&s, &id, "input").await;
    let p = prompt(&s, &id, "input").await;
    let error = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once,
        })
        .await
        .unwrap_err();
    assert_eq!(serde_json::to_value(error).unwrap(), "invalid_input");
    assert!(s.snapshot().plugins[&id].paused.is_none());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the pinned Bun executable"]
async fn review_expiring_permit_stops_worker_without_pausing_plugin() {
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
        Arc::new(Fake),
        Arc::new(Fake),
    );
    let path = dir.path().join("expiry.zip");
    let late = dir.path().join("late");
    let script=r#"export default {commands:{async echo(){await Bun.sleep(1700);await Bun.write(LATE,"late");return {type:"text",content:"late"}}}}"#.replace("LATE",&serde_json::to_string(&late).unwrap());
    fs::write(&path, package(VALID, &script, None)).unwrap();
    let id = install(&s, &path, true).await;
    let p = prompt(&s, &id, "expiry").await;
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Expired)
    ));
    assert!(!late.exists());
    assert!(s.snapshot().plugins[&id].paused.is_none());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the pinned Bun executable"]
async fn review_new_option_list_invalidates_unsaved_value_and_optional_can_be_cleared() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let path = dir.path().join("draft.zip");
    let mut m: Value = serde_json::from_str(CONTENT_V2).unwrap();
    m["settings"][0]["required"] = json!(false);
    let script = r#"let count=0;export default {commands:{echo:({settings})=>({type:"text",content:"route" in settings?"found":"absent"}),changes(){}},
        options:{route(){return ++count%3!==2?[{value:"A",label:"A"},{value:"B",label:"B"}]:[]}}}"#;
    fs::write(&path, package(&m.to_string(), script, None)).unwrap();
    let id = install(&s, &path, true).await;
    for _ in 0..2 {
        s.dispatch(options(&id)).await.unwrap();
        s.dispatch(options(&id)).await.unwrap();
        assert!(matches!(
            s.dispatch(Action::Configure {
                id: id.clone(),
                settings: Map::from([("route".into(), "B".into())])
            })
            .await,
            Err(Error::ConfigurationRequired)
        ));
        s.dispatch(Action::Configure {
            id: id.clone(),
            settings: Map::from([("route".into(), "".into())]),
        })
        .await
        .unwrap();
        let p = prompt(&s, &id, "cleared").await;
        assert!(
            matches!(s.dispatch(Action::Run{permit:p.permit,access:Access::Once}).await,Ok(Reply::Output(v)) if v["content"]=="absent")
        );
        s.dispatch(options(&id)).await.unwrap();
        configure(&s, &id, "A").await;
    }
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the pinned Bun executable"]
async fn a_rejected_choice_survives_other_changes_until_the_list_offers_it_again() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let path = dir.path().join("draft.zip");
    let mut m: Value = serde_json::from_str(CONTENT_V2).unwrap();
    m["settings"][1] = json!({"id":"label","kind":"text","title":"Label"});
    let list = dir.path().join("offered");
    let script = r#"export default {preflight(){},commands:{echo(){},changes(){}},
        options:{async route(){return await Bun.file(LIST).exists()?[{value:"A",label:"A"}]:[]}}}"#
        .replace("LIST", &json!(list).to_string());
    fs::write(&path, package(&m.to_string(), &script, None)).unwrap();
    let id = install(&s, &path, true).await;
    configure(&s, &id, "A").await;
    s.dispatch(options(&id)).await.unwrap();
    assert_eq!(s.snapshot().plugins[&id].needs_configuration, ["route"]);
    s.dispatch(Action::Configure {
        id: id.clone(),
        settings: Map::from([("label".into(), "changed".into())]),
    })
    .await
    .unwrap();
    let item = s.snapshot().plugins[&id].clone();
    assert_eq!(item.needs_configuration, ["route"]);
    assert_eq!(
        (&*item.settings["route"], &*item.settings["label"]),
        ("A", "changed")
    );
    fs::write(&list, "").unwrap();
    s.dispatch(options(&id)).await.unwrap();
    let ready = s.snapshot().plugins[&id].clone();
    assert!(ready.needs_configuration.is_empty());
    assert_eq!(ready.generation, item.generation);
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64", debug_assertions))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the pinned Bun executable"]
async fn review_dev_fallback_restores_the_verified_versions_configuration_state() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let path = dir.path().join("dev");
    fs::create_dir(&path).unwrap();
    for file in ["LICENSE", "README.md"] {
        fs::write(path.join(file), "fixture").unwrap();
    }
    for required in [true, false] {
        let mut m: Value = serde_json::from_str(CONTENT_V2).unwrap();
        m["id"] = json!(if required { "sample.one" } else { "sample.two" });
        m["settings"][0]["required"] = json!(false);
        let mut id = String::new();
        for good in [true, false] {
            m["settings"][1] =
                json!({"id":"label","kind":"text","title":"Label","required":required==good});
            fs::write(path.join("plugin.json"), encode(&m)).unwrap();
            fs::write(
                path.join("index.js"),
                if good {
                    "export default {commands:{echo(){},changes(){}},options:{route(){return []}}}"
                } else {
                    "export default {commands:{}}"
                },
            )
            .unwrap();
            let Reply::Preview(pre) = s
                .dispatch(Action::Develop { path: path.clone() })
                .await
                .unwrap()
            else {
                panic!()
            };
            id = pre.id;
            s.dispatch(Action::Install {
                token: pre.token,
                enable: true,
            })
            .await
            .unwrap();
            let result = s.dispatch(options(&id)).await;
            if good {
                result.unwrap();
            } else {
                assert!(matches!(result, Err(Error::Load)));
            }
        }
        let result = s.dispatch(authorize(&id, "fallback")).await;
        if required {
            assert!(matches!(result, Err(Error::ConfigurationRequired)));
        } else {
            assert!(matches!(result, Ok(Reply::Prompt(_))));
        }
    }
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the isolated SDK loopback fixture"]
async fn fixed_api_endpoint_changes_during_preflight_never_send_content() {
    let root = PathBuf::from(
        std::env::var_os("YEZI_TEST_V2").expect("run scripts/test-windows-plugin-runtime.ps1"),
    );
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let id = install(&s, &root.join("content.zip"), true).await;
    s.dispatch(Action::Configure {
        id: id.clone(),
        settings: Map::from([
            ("route".into(), "team/A".into()),
            ("compact".into(), "true".into()),
        ]),
    })
    .await
    .unwrap();
    let p = prompt(&s, &id, "switch").await;
    let result = s
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Always,
        })
        .await;
    assert!(matches!(result, Err(Error::ServiceUnavailable)));
    let installed = &s.snapshot().plugins[&id];
    assert!(installed.grants.is_empty() && installed.paused.is_none());
    assert!(!root.join("delivery").exists());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn result_references_are_bound_to_one_request_selection_and_public_source() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let source = Arc::new(Catalog::default());
    let s = selection_service(dir.path(), source.clone());
    let path = dir.path().join("selection.zip");
    fs::write(
        &path,
        package(
            SELECTION_V2,
            r#"export default {commands:{
        compare({input}) {return {type:"table",columns:[{key:"x",title:"X"}],
            rows:input.items.map(row=>({ref:row.ref,cells:{x:null}})).reverse()}}
    }}"#,
            None,
        ),
    )
    .unwrap();
    let id = install(&s, &path, true).await;
    let run = |request: &'static str| async {
        let Reply::Prompt(p) = s.dispatch(select(&id, request)).await.unwrap() else {
            panic!()
        };
        let Reply::Selection(value) = s
            .dispatch(Action::Run {
                permit: p.permit.clone(),
                access: Access::Once,
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(value.valid_ms > 0);
        assert_eq!(json!(value)["receipt"], value.receipt);
        let token = value.receipt;
        assert_ne!(p.permit, token);
        (token, p)
    };
    let (receipt, p) = run("first").await;
    let (second, q) = run("second").await;
    let inspect = |request: &str, receipt: &str, row: Option<&SelectionRow>| Action::Inspect {
        request: request.into(),
        receipt: receipt.into(),
        reference: row.map(|r| r.reference.clone()),
    };
    let back = || inspect("first", &receipt, None);
    let detail = || inspect("first", &receipt, Some(&p.selection[1]));
    for action in [
        inspect("first", &p.permit, Some(&p.selection[1])),
        inspect("second", &receipt, Some(&p.selection[1])),
        inspect("first", &receipt, Some(&q.selection[0])),
        inspect("second", &second, Some(&p.selection[0])),
    ] {
        assert!(s.dispatch(action).await.is_err());
    }
    let Reply::Detail(target) = s.dispatch(detail()).await.unwrap() else {
        panic!()
    };
    assert_eq!(target.id, "b/second");
    assert_eq!(target.name, "SECOND");
    assert!(s.dispatch(back()).await.is_ok());
    for _ in 0..2 {
        s.dispatch(Action::Cancel {
            request: "first".into(),
        })
        .await
        .unwrap();
    }
    assert!(s.dispatch(detail()).await.is_err());
    assert!(s.dispatch(back()).await.is_err());
    let another = || inspect("second", &second, None);
    assert!(s.dispatch(another()).await.is_ok());
    source.0.store(true, std::sync::atomic::Ordering::Release);
    assert!(s.dispatch(another()).await.is_err());
    source.0.store(false, std::sync::atomic::Ordering::Release);
    assert!(
        s.dispatch(another()).await.is_err(),
        "stale mappings must not resurrect"
    );
    let (third, _) = run("third").await;
    s.dispatch(Action::Revoke { id: id.clone() }).await.unwrap();
    assert!(s.dispatch(inspect("third", &third, None)).await.is_err());
    s.shutdown().await;
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod lifecycle;

#[tokio::test]
async fn changing_only_the_publication_date_invalidates_the_preview() {
    use std::sync::atomic::Ordering::Release;
    let dir = tempfile::tempdir().unwrap();
    let catalog = Arc::new(Catalog::default());
    let s = selection_service(dir.path(), catalog.clone());
    let path = dir.path().join("compare.zip");
    fs::write(&path, zip(SELECTION_V2)).unwrap();
    let id = install(&s, &path, true).await;
    catalog.1.store(100, Release);
    let Reply::Prompt(p) = s.dispatch(select(&id, "current")).await.unwrap() else {
        panic!()
    };
    assert_eq!(p.selection[0].values["latest_version"], "1.0");
    assert!(!serde_json::to_string(&p).unwrap().contains("published_at"));
    catalog.1.store(101, Release);
    assert!(matches!(
        s.dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once
        })
        .await,
        Err(Error::Stale)
    ));
    assert!(s.snapshot().runtime.pid.is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the pinned YEZI_TEST_BUN_EXE"]
async fn reviewed_content_examples_need_no_service_and_still_require_consent() {
    let dir = tempfile::tempdir().unwrap();
    provision(dir.path());
    let s = service(dir.path());
    let mut v1: Value = serde_json::from_str(VALID).unwrap();
    v1["publisher"] = json!("Fixture");
    v1["commands"].as_array_mut().unwrap().push(json!({
        "id":"changes","title":"Changes","location":"app.changelog.actions"
    }));
    v1["permissions"]["content"] = json!(["readme", "changelog"]);
    let mut v2: Value = serde_json::from_str(CONTENT_V2).unwrap();
    v2["requires"] = json!([
        "content.readme",
        "content.changelog",
        "result.text",
        "result.markdown"
    ]);
    v2["permissions"]["network"] = json!([]);
    v2["settings"] = json!([]);
    v2["forwarding"] = json!(false);
    v2["paid"] = json!(false);
    let script = r#"
        function echo(ctx) {
            if (api === 1 ? ('input' in ctx || !('text' in ctx)) : ('text' in ctx || !('input' in ctx))) throw Error()
            const body=api === 1 ? ctx.text : ctx.input.text
            return {type:'text',content:body}
        }
        export default {commands:{echo,changes:ctx=>({...echo(ctx),type:'markdown'})}}
    "#;
    let mut host = None;
    for manifest in [v1, v2] {
        let api = manifest["api"].as_u64().unwrap();
        let path = dir.path().join(format!("offline-{api}.zip"));
        let entry = format!("const api={api};{script}");
        fs::write(&path, package(&manifest.to_string(), &entry, None)).unwrap();
        let id = install(&s, &path, true).await;
        let installed = &s.snapshot().plugins[&id].package;
        let expected = std::collections::BTreeSet::from([
            "content.readme",
            "content.changelog",
            "result.text",
            "result.markdown",
        ]);
        assert_eq!(installed.manifest.capabilities(), expected);
        if api == 1 {
            assert!(installed.manifest.requires.is_empty());
        } else {
            assert_eq!(
                installed
                    .manifest
                    .requires
                    .iter()
                    .map(String::as_str)
                    .collect::<std::collections::BTreeSet<_>>(),
                expected
            );
        }
        println!("FIXTURE content-v{api}.zip {}", installed.digest);
        for (kind, command, expected) in [
            (Kind::Readme, "echo", "text"),
            (Kind::Changelog, "changes", "markdown"),
        ] {
            let mut reference = reference();
            reference.kind = kind;
            if kind == Kind::Changelog {
                reference.release_id = Some("42".into());
                reference.tag = Some("2.0".into());
            }
            let Reply::Prompt(p) = s
                .dispatch(Action::Authorize {
                    id: id.clone(),
                    command: command.into(),
                    locale: "en".into(),
                    request: nonce(),
                    reference,
                })
                .await
                .unwrap()
            else {
                panic!()
            };
            assert!(!p.granted);
            let run = || Action::Run {
                permit: p.permit.clone(),
                access: Access::Once,
            };
            let Reply::Output(value) = s.dispatch(run()).await.unwrap() else {
                panic!()
            };
            assert_eq!(value["type"], expected);
            assert_eq!(value["content"], BODY);
            assert!(matches!(s.dispatch(run()).await, Err(Error::Expired)));
            let pid = s.snapshot().runtime.pid.unwrap();
            assert_eq!(*host.get_or_insert(pid), pid);
        }
        assert!(s.snapshot().plugins[&id].grants.is_empty());
    }
    s.shutdown().await;
}
