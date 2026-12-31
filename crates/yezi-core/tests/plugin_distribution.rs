#![cfg(yezi_desktop)]

//! Acceptance tests for artifacts built outside Cargo, with a fresh user profile per case.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_core::services::plugins::{Action, Reply, RuntimeState};

fn profile(dir: &Path, resources: &Path) -> Arc<CoreRuntime> {
    let mut options = BootstrapOptions::new(tokio::runtime::Handle::current());
    options.background_tasks = false;
    options.init_logger = false;
    options.register_protocol = false;
    options.data_dir = Some(dir.into());
    options.plugin_resources = Some(resources.into());
    CoreRuntime::bootstrap(options).unwrap()
}

async fn install(core: &CoreRuntime, action: Action) -> String {
    let Reply::Preview(preview) = core.plugins.dispatch(action).await.unwrap() else {
        panic!("missing preview")
    };
    let id = preview.id.clone();
    core.plugins
        .dispatch(Action::Install {
            token: preview.token,
            enable: true,
        })
        .await
        .unwrap();
    id
}

fn fixture(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).expect("requires isolated package fixtures"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires freshly built independent v2 packages and the v1 compatibility fixture"]
async fn independent_public_archives() {
    let bundles = resources();
    let profile_dir = tempfile::tempdir().unwrap();
    let initial = profile(profile_dir.path(), &bundles);
    let mut files: Vec<_> = initial
        .plugins
        .snapshot()
        .discovery
        .iter()
        .map(|o| o.package.manifest.id.clone())
        .collect();
    assert!(initial.shutdown().await);
    files.sort();
    assert_eq!(files.len(), 4);
    for installed in [&files[..1], &files[1..], &files[..]] {
        let dir = tempfile::tempdir().unwrap();
        let core = profile(dir.path(), &bundles);
        let mut ids = Vec::new();
        for (i, name) in installed.iter().enumerate() {
            let id = install(&core, Action::Bundled { name: name.clone() }).await;
            let snapshot = core.plugins.snapshot();
            let p = &snapshot.plugins[&id];
            assert_eq!(p.package.manifest.api, 2);
            if p.package.manifest.uses_chat() {
                assert_eq!(p.package.manifest.commands.len(), 2);
                assert!(p.needs_configuration.is_empty());
                ids.push(id);
                continue;
            }
            assert!(p.package.manifest.provides_chat());
            assert_eq!(p.needs_configuration, ["model"]);
            let mut settings = p.settings.clone();
            settings.insert("model".into(), format!("group/{i}"));
            core.plugins
                .dispatch(if p.package.manifest.permissions.endpoint.is_some() {
                    Action::ConfigureEndpoint {
                        id: id.clone(),
                        generation: p.generation.clone(),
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
            ids.push(id);
        }
        let legacy = install(
            &core,
            Action::Preview {
                path: fixture("YEZI_TEST_PACKAGES").join("a.zip"),
            },
        )
        .await;
        let s = core.plugins.snapshot();
        assert_eq!(s.plugins.len(), ids.len() + 1);
        assert_eq!(s.plugins[&legacy].package.manifest.api, 1);
        assert!(!s.plugins[&legacy].settings.contains_key("model"));
        for (i, id) in ids.iter().enumerate() {
            if s.plugins[id].package.manifest.provides_chat() {
                assert_eq!(s.plugins[id].settings["model"], format!("group/{i}"));
            } else {
                assert!(!s.plugins[id].settings.contains_key("model"));
            }
            assert!(s.plugins[id].grants.is_empty());
        }
        assert!(
            s.runtime.pid.is_none()
                && matches!(
                    s.runtime.state,
                    RuntimeState::Missing | RuntimeState::Unsupported
                )
        );
        println!("separate profiles {ids:?}, v1 {legacy}, no host");
        assert!(core.shutdown().await);
    }
}

fn resources() -> PathBuf {
    std::env::var_os("YEZI_TEST_OFFICIAL")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires both release artifacts and the pinned distribution index"]
async fn pinned_distribution_is_discoverable_but_never_installed_by_default() {
    use yezi_core::services::plugins::{OfferAction, Source};
    let dir = tempfile::tempdir().unwrap();
    let core = profile(dir.path(), &resources());
    let snapshot = core.plugins.snapshot();
    assert!(!snapshot.bundle_error);
    assert_eq!(snapshot.discovery.len(), 4);
    assert!(snapshot.plugins.is_empty());
    for item in snapshot.discovery {
        assert_eq!(item.package.source, Source::Bundled);
        assert_eq!(item.action, OfferAction::Install);
        let id = install(
            &core,
            Action::Bundled {
                name: item.package.manifest.id.clone(),
            },
        )
        .await;
        let s = core.plugins.snapshot();
        assert_eq!(s.plugins[&id].package.digest, item.package.digest);
        assert!(s.runtime.pid.is_none());
        if item.package.manifest.provides_chat() {
            assert_eq!(s.plugins[&id].needs_configuration, ["model"]);
        } else {
            assert!(s.plugins[&id].needs_configuration.is_empty());
        }
    }
    assert!(core.shutdown().await);
    let core = profile(dir.path(), &resources());
    assert!(core
        .plugins
        .snapshot()
        .discovery
        .iter()
        .all(|o| o.action == OfferAction::Installed));
    assert!(core.plugins.snapshot().runtime.pid.is_none());
    assert!(core.shutdown().await);
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod gateway {
    use super::*;
    use std::{fs, time::Duration};
    use yezi_core::services::plugins::{fixtures, Access, Error, Reference};

    fn authorize(core: &CoreRuntime, id: &str, r: &Reference, request: &str) -> Action {
        let snapshot = core.plugins.snapshot();
        let command = snapshot.plugins[id]
            .package
            .manifest
            .commands
            .iter()
            .find(|c| c.location == r.kind.location())
            .unwrap();
        Action::Authorize {
            id: id.into(),
            command: command.id.clone(),
            reference: r.clone(),
            request: request.into(),
            locale: "en-US".into(),
        }
    }

    async fn approved(core: &CoreRuntime, id: &str, r: &Reference, request: &str) -> Action {
        let Reply::Prompt(prompt) = core
            .plugins
            .dispatch(authorize(core, id, r, request))
            .await
            .unwrap()
        else {
            panic!("no permission prompt")
        };
        assert!(!prompt.granted);
        Action::Run {
            permit: prompt.permit,
            access: Access::Once,
        }
    }

    fn visibility(core: &CoreRuntime, private: Option<bool>) {
        let endpoint = yezi_model::github_meta::github_repo_endpoint("acme", "widget");
        let db = core.state.db().unwrap();
        if let Some(private) = private {
            db.save_etag(
                &endpoint,
                "test",
                &serde_json::json!({"full_name":"acme/widget","private":private}).to_string(),
                yezi_core::now_secs(),
            )
            .unwrap();
        } else {
            db.delete_etag(&endpoint).unwrap();
        }
    }

    async fn reject_invalid_sources(
        core: &CoreRuntime,
        id: &str,
        r: &Reference,
        release: &Reference,
    ) {
        for (privacy, error) in [(None, Error::MissingEvidence), (Some(true), Error::Denied)] {
            visibility(core, privacy);
            assert_eq!(
                core.plugins
                    .dispatch(authorize(core, id, r, "invisible"))
                    .await
                    .unwrap_err(),
                error
            );
        }
        visibility(core, Some(false));
        let mut switched = r.clone();
        switched.language = "zh".into();
        assert_eq!(
            core.plugins
                .dispatch(authorize(core, id, &switched, "language"))
                .await
                .unwrap_err(),
            Error::MissingEvidence
        );
        let run = approved(core, id, release, "retagged").await;
        let endpoint = yezi_model::github_meta::github_latest_release_endpoint("acme", "widget");
        core.state
            .db()
            .unwrap()
            .save_etag(
                &endpoint,
                "retagged",
                r#"{"tag_name":"2.0.0","id":43,"body":"replacement"}"#,
                yezi_core::now_secs(),
            )
            .unwrap();
        assert_eq!(core.plugins.dispatch(run).await.unwrap_err(), Error::Stale);
        core.state.db().unwrap().delete_etag(&endpoint).unwrap();
        assert!(core.plugins.snapshot().runtime.pid.is_none());
    }

    async fn invalidate_during_call(
        core: &CoreRuntime,
        id: &str,
        r: &Reference,
        control: &Path,
        stage: &str,
    ) {
        fs::write(control.join("mode"), stage).unwrap();
        let run = approved(core, id, r, stage).await;
        let replace = async {
            let pending = control.join(format!("{stage}.pending"));
            tokio::time::timeout(Duration::from_secs(8), async {
                while !pending.is_file() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("gateway did not reach evidence checkpoint");
            visibility(core, Some(true));
            fs::write(control.join(format!("{stage}.changed")), "").unwrap();
        };
        let (failed, ()) = tokio::join!(core.plugins.dispatch(run), replace);
        assert_eq!(failed.unwrap_err(), Error::Denied);
        assert!(core.plugins.snapshot().plugins[id].grants.is_empty());
        visibility(core, Some(false));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires the ephemeral server and pinned runtime in plugins/acceptance.ts"]
    async fn official_commands_are_independent() {
        let control = fixture("YEZI_TEST_GATEWAY");
        assert_eq!(control, fixture("XDG_CONFIG_HOME"));
        assert!(control.join("magpie/settings.json").is_file());
        let dir = tempfile::tempdir().unwrap();
        let rt = profile(dir.path(), &resources());
        let core = rt.as_ref();
        let build = core.plugins.snapshot().runtime;
        let dest = dir
            .path()
            .join("plugins")
            .join(core.channel.as_str())
            .join("runtime")
            .join(build.version);
        fs::create_dir_all(&dest).unwrap();
        let exe = fixture("YEZI_TEST_BUN_EXE");
        let pin = yezi_core::config::ProjectConfig::default().plugins;
        assert_eq!(
            yezi_core::sha256_digest_hex(&fs::read(&exe).unwrap()),
            pin["windows-x86_64"]["binary"].as_str().unwrap()
        );
        fs::copy(exe, dest.join("bun.exe")).unwrap();
        let [r, release] = fixtures::seed(core);
        let mut ids = Vec::new();
        let mut provider = String::new();
        for offer in core.plugins.snapshot().discovery {
            if offer.package.manifest.permissions.endpoint.is_some() {
                continue;
            }
            let id = install(
                core,
                Action::Bundled {
                    name: offer.package.manifest.id.clone(),
                },
            )
            .await;
            if offer.package.manifest.provides_chat() {
                provider = id;
            } else {
                assert!(matches!(
                    core.plugins
                        .dispatch(authorize(core, &id, &r, "missing"))
                        .await,
                    Err(Error::ProviderRequired)
                ));
                ids.push(id);
            }
        }
        core.plugins
            .dispatch(Action::Configure {
                id: provider.clone(),
                settings: [("model".into(), "org/one/A".into())].into(),
            })
            .await
            .unwrap();
        let first = &ids[0];
        let second = &ids[1];
        reject_invalid_sources(core, first, &r, &release).await;
        let revoked = approved(core, first, &r, "revoked").await;
        core.plugins
            .dispatch(Action::Revoke { id: first.clone() })
            .await
            .unwrap();
        assert!(matches!(
            core.plugins.dispatch(revoked).await,
            Err(Error::Expired | Error::Stale)
        ));
        assert!(core.plugins.snapshot().runtime.pid.is_none());
        let mode = |s: &str| fs::write(control.join("mode"), s).unwrap();
        for (state, error) in [
            ("down", Error::ServiceUnavailable),
            ("removed", Error::ProviderRequired),
        ] {
            mode(state);
            let action = approved(core, first, &r, state).await;
            assert_eq!(core.plugins.dispatch(action).await.unwrap_err(), error);
            let s = core.plugins.snapshot();
            assert!(s.plugins[first].grants.is_empty() && s.plugins[first].paused.is_none());
            assert_eq!(s.plugins[&provider].settings["model"], "org/one/A");
        }

        mode("restored");
        assert!(matches!(
            core.plugins
                .dispatch(authorize(core, first, &r, "still-invalid"))
                .await,
            Err(Error::ProviderRequired)
        ));
        let Reply::Output(choices) = core
            .plugins
            .dispatch(Action::Options {
                id: provider.clone(),
                key: "model".into(),
                request: "manual-load".into(),
                locale: "en-US".into(),
            })
            .await
            .unwrap()
        else {
            panic!("no choices")
        };
        assert_eq!(choices[0]["value"], "org/one/A");
        core.plugins
            .dispatch(Action::Configure {
                id: provider.clone(),
                settings: [("model".into(), "org/one/A".into())].into(),
            })
            .await
            .unwrap();
        mode("parallel");
        let a = approved(core, first, &r, "cancelled").await;
        let b = approved(core, second, &r, "unrelated").await;
        let wait_for_both = async {
            tokio::time::timeout(Duration::from_secs(8), async {
                while !control.join("both").is_file() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("both requests must be in flight");
            let pid = core.plugins.snapshot().runtime.pid.unwrap();
            core.plugins
                .dispatch(Action::Cancel {
                    request: "cancelled".into(),
                })
                .await
                .unwrap();
            fs::write(control.join("release"), "").unwrap();
            pid
        };
        let (cancelled, unrelated, pid) = tokio::join!(
            core.plugins.dispatch(a),
            core.plugins.dispatch(b),
            wait_for_both
        );
        assert!(matches!(cancelled, Err(Error::Cancelled)));
        let Ok(Reply::Output(output)) = unrelated else {
            panic!("other worker interrupted: {unrelated:?}")
        };
        assert!(output["content"]
            .as_str()
            .unwrap()
            .contains("Sample README"));
        assert_eq!(core.plugins.snapshot().runtime.pid, Some(pid));
        for stage in ["checking", "delivering"] {
            invalidate_during_call(core, first, &r, &control, stage).await;
        }
        println!("Private or missing evidence, changed language and reissued tag blocked; late delivery discarded");
        mode("retry");
        let Action::Run { permit, .. } = approved(core, first, &r, "explicit-retry").await else {
            panic!()
        };
        let retry = Action::Run {
            permit,
            access: Access::Always,
        };
        assert!(matches!(
            core.plugins.dispatch(retry).await,
            Ok(Reply::Output(_))
        ));
        assert_eq!(core.plugins.snapshot().runtime.pid, Some(pid));
        mode("switch");
        let Reply::Prompt(p) = core
            .plugins
            .dispatch(authorize(core, first, &r, "switched"))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(p.granted);
        assert_eq!(
            core.plugins
                .dispatch(Action::Run {
                    permit: p.permit,
                    access: Access::Once
                })
                .await
                .unwrap_err(),
            Error::ProviderRequired
        );
        let s = core.plugins.snapshot();
        assert!(s.plugins[first].grants.is_empty());
        assert_eq!(s.plugins[&provider].needs_configuration, ["model"]);
        let settings = s.plugins[&provider].settings.clone();
        assert_eq!(
            core.plugins
                .dispatch(Action::Configure {
                    id: provider.clone(),
                    settings: settings.clone()
                })
                .await
                .unwrap_err(),
            Error::ConfigurationRequired
        );
        core.plugins
            .dispatch(Action::Options {
                id: provider.clone(),
                key: "model".into(),
                request: "refresh".into(),
                locale: "en-US".into(),
            })
            .await
            .unwrap();
        core.plugins
            .dispatch(Action::Configure {
                id: provider.clone(),
                settings,
            })
            .await
            .unwrap();
        let _ = approved(core, first, &r, "confirm-new-port").await;
        core.plugins
            .dispatch(Action::Cancel {
                request: "confirm-new-port".into(),
            })
            .await
            .unwrap();
        println!("Two concurrent commands in PID {pid}, cancelled first, received second; explicit retry succeeded");
        assert!(core.shutdown().await);
    }
}
