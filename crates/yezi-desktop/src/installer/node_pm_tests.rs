use super::*;

#[test]
fn lifecycle_guard_pinned_node_update_rechecks_the_installed_package() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = if cfg!(windows) {
        tmp.path().join("node_modules/demo")
    } else {
        tmp.path().join("lib/node_modules/demo")
    };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        tmp.path().join(&pm_binary_names(NodePm::Npm)[0]),
        b"never run",
    )
    .unwrap();
    let plan = || {
        plan_pm_invocation(
            NodePm::Npm,
            PmOp::upgrade(Some("2.0.0")).unwrap(),
            "demo",
            &dir,
        )
    };
    let write = |name: &str, version: &str| {
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"name":name,"version":version}).to_string(),
        )
        .unwrap()
    };
    write("demo", "1.0.0");
    assert!(plan().is_ok());
    let alias = dir.with_file_name("alias");
    std::fs::create_dir(&alias).unwrap();
    std::fs::copy(dir.join("package.json"), alias.join("package.json")).unwrap();
    assert!(plan_pm_invocation(
        NodePm::Npm,
        PmOp::upgrade(Some("2.0.0")).unwrap(),
        "demo",
        &alias
    )
    .is_err());
    for version in ["3.0.0", "2.0.0", "2.0.0+build"] {
        write("demo", version);
        assert!(matches!(plan(), Err(crate::AppError::AlreadyCurrent)));
    }
    for (name, version) in [("other", "1.0.0"), ("demo", "bad")] {
        write(name, version);
        assert!(plan().is_err(), "{name}@{version}");
    }
    std::fs::remove_file(dir.join("package.json")).unwrap();
    assert!(plan().is_err());
}

#[test]
fn lifecycle_guard_node_release_tags_produce_only_exact_versions() {
    for tag in ["v2.0.0", "rust-v2.0.0", "sdk-typescript-v2.0.0"] {
        let candidate = yezi_model::version::exact_release_version(tag)
            .unwrap()
            .to_string();
        assert!(PmOp::upgrade(Some(tag)).is_err());
        let op = PmOp::upgrade(Some(&candidate)).unwrap();
        assert_eq!(op.args(NodePm::Npm, "tool").last().unwrap(), "tool@2.0.0");
    }
    for tag in ["v2.0", "v2.x", "v26.02-v1.5.7-R2", "rust-v2.0.0 --force"] {
        assert!(yezi_model::version::exact_release_version(tag).is_none());
    }
}

#[tokio::test]
async fn lifecycle_guard_node_fallback_verifies_exact_registry_identity() {
    let srv = yezi_net::test_support::serve(|req| {
        assert!(!req.to_ascii_lowercase().contains("authorization"));
        if req.starts_with("GET /@org%2Ftool/2.0.0 ") {
            yezi_net::test_support::Reply::ok(r#"{"name":"@org/tool","version":"2.0.0"}"#)
        } else if req.starts_with("GET /@org%2Ftool/3.0.0 ") {
            yezi_net::test_support::Reply::ok(r#"{"name":"other","version":"3.0.0"}"#)
        } else if req.starts_with("GET /@org%2Ftool/4.0.0 ") {
            yezi_net::test_support::Reply::ok(r#"{"name":"@org/tool","version":"5.0.0"}"#)
        } else {
            yezi_net::test_support::Reply::status("404 Not Found")
        }
    })
    .await;
    let confirm = |tag| confirm_npm_release_from_registry(&srv.base, "@org/tool", tag);
    assert_eq!(confirm("rust-v2.0.0").await.unwrap(), "2.0.0");
    assert_eq!(confirm("v2.0.0").await.unwrap(), "2.0.0");
    for tag in ["v3.0.0", "v4.0.0", "v5.0.0", "invalid"] {
        assert!(confirm(tag).await.is_err());
    }
}

#[test]
fn confirmed_node_update_uses_only_the_requested_exact_version() {
    for pm in [NodePm::Npm, NodePm::Pnpm, NodePm::Yarn, NodePm::Bun] {
        let args = PmOp::upgrade(Some("2.1.0-rc.1"))
            .unwrap()
            .args(pm, "@org/tool");
        assert_eq!(args.last().unwrap(), "@org/tool@2.1.0-rc.1");
        assert_eq!(
            PmOp::upgrade(None).unwrap().args(pm, "tool"),
            pm.upgrade_args("tool")
        );
    }
    for value in ["", "latest", "^1.0.0", "1.0.0 --force", "2.x"] {
        assert!(PmOp::upgrade(Some(value)).is_err());
    }
}

#[test]
fn validate_npm_package_name_strictly_filters_unsafe_inputs() {
    for ok in ["@openai/codex", "opencode-ai", "foo.bar", "my_tool-1"] {
        assert_eq!(validate_npm_package_name(ok).unwrap(), ok);
    }
    for bad in [
        "",
        "   ",
        "opencode-ai ",
        "@openai/codex; rm -rf /",
        "../evil",
        "@scope/../evil",
        "git+https://github.com/a/b",
        "https://registry.npmjs.org/foo",
        "foo bar",
        ".hidden",
        "_internal",
        "pkg&&calc",
    ] {
        assert!(
            validate_npm_package_name(bad).is_err(),
            "{bad:?} must be rejected"
        );
    }
}

#[test]
fn parse_public_npm_registry_ignores_auth_tokens_and_credentials() {
    let npmrc = r#"
//registry.npmjs.org/:_authToken=npm_secret_token
_authToken="top-secret"
_password=secret
username=alice
registry = "https://registry.npmmirror.com/" # mirror
"#;
    assert_eq!(
        parse_public_npm_registry_from_npmrc(npmrc).as_deref(),
        Some("https://registry.npmmirror.com")
    );

    let cred_url = "registry=https://user:pass@registry.example.com/\n";
    assert!(parse_public_npm_registry_from_npmrc(cred_url).is_none());

    let token_only = "//registry.npmjs.org/:_authToken=npm_secret_token\n";
    assert!(parse_public_npm_registry_from_npmrc(token_only).is_none());
}

#[tokio::test]
async fn fetch_latest_npm_version_queries_registry_without_github_token() {
    let srv = yezi_net::test_support::serve(|req| {
        assert!(
            !req.to_ascii_lowercase().contains("authorization"),
            "npm registry request must never carry Authorization header: {req}"
        );
        if req.starts_with("GET /@openai%2Fcodex/latest ") {
            yezi_net::test_support::Reply::ok(r#"{"name":"@openai/codex","version":"0.9.1"}"#)
        } else {
            yezi_net::test_support::Reply::status("404 Not Found")
        }
    })
    .await;

    let ver = fetch_latest_npm_version_from_registry(&srv.base, "@openai/codex")
        .await
        .expect("should parse version");
    assert_eq!(ver, "0.9.1");
}

#[tokio::test]
async fn fetch_latest_npm_version_falls_back_to_packument_for_scoped_packages() {
    let srv = yezi_net::test_support::serve(|req| {
        if req.starts_with("GET /@openai%2Fcodex/latest ") {
            yezi_net::test_support::Reply::status("405 Method Not Allowed")
        } else if req.starts_with("GET /@openai%2Fcodex ") {
            yezi_net::test_support::Reply::ok(r#"{"dist-tags":{"latest":"0.9.2"}}"#)
        } else {
            yezi_net::test_support::Reply::status("404 Not Found")
        }
    })
    .await;
    let ver = fetch_latest_npm_version_from_registry(&srv.base, "@openai/codex")
        .await
        .expect("packument fallback");
    assert_eq!(ver, "0.9.2");
}

fn os(s: &str) -> OsString {
    OsString::from(s)
}

#[test]
fn global_target_binds_each_package_manager_to_the_packages_own_location() {
    let base = Path::new(if cfg!(target_os = "windows") {
        r"D:\node"
    } else {
        "/opt/node"
    });

    // npm：Windows 平铺 prefix / Unix lib 布局
    let npm_pkg = if cfg!(target_os = "windows") {
        base.join("node_modules").join("@openai").join("codex")
    } else {
        base.join("lib")
            .join("node_modules")
            .join("@openai")
            .join("codex")
    };
    let t = resolve_global_target(NodePm::Npm, "@openai/codex", &npm_pkg).unwrap();
    assert_eq!(
        t.extra_args,
        vec![os("--prefix"), base.as_os_str().to_os_string()]
    );

    // pnpm：<PNPM_HOME>/global/5/node_modules/<pkg>
    let pnpm_home = base.join("pnpm");
    let pnpm_pkg = pnpm_home
        .join("global")
        .join("5")
        .join("node_modules")
        .join("opencode-ai");
    let t = resolve_global_target(NodePm::Pnpm, "opencode-ai", &pnpm_pkg).unwrap();
    assert_eq!(
        t.extra_args,
        vec![
            os("--global-dir"),
            pnpm_home.join("global").into_os_string(),
            os("--global-bin-dir"),
            pnpm_home.clone().into_os_string(),
        ]
    );

    // yarn：<global-folder>/node_modules/<pkg>
    let yarn_folder = base.join("yarn").join("global");
    let t = resolve_global_target(
        NodePm::Yarn,
        "opencode-ai",
        &yarn_folder.join("node_modules").join("opencode-ai"),
    )
    .unwrap();
    assert_eq!(
        t.extra_args,
        vec![os("--global-folder"), yarn_folder.into_os_string()]
    );

    // bun：<BUN_INSTALL>/install/global/node_modules/<pkg>
    let bun_base = base.join(".bun");
    let t = resolve_global_target(
        NodePm::Bun,
        "opencode-ai",
        &bun_base
            .join("install")
            .join("global")
            .join("node_modules")
            .join("opencode-ai"),
    )
    .unwrap();
    assert!(t.extra_args.is_empty());
    assert_eq!(t.envs, vec![("BUN_INSTALL", bun_base.into_os_string())]);

    // 路径与包名不对应、Volta 托管：拒绝自动执行
    assert!(resolve_global_target(NodePm::Npm, "@openai/codex", &base.join("codex")).is_err());
    let volta_pkg = base
        .join("tools")
        .join("image")
        .join("packages")
        .join("opencode-ai")
        .join("lib")
        .join("node_modules")
        .join("opencode-ai");
    let err = resolve_global_target(NodePm::Npm, "opencode-ai", &volta_pkg).unwrap_err();
    assert!(err.contains("volta install opencode-ai"));
}

#[tokio::test]
async fn run_pm_command_drains_large_output_and_enforces_timeout() {
    // 输出远超管道缓冲（~64KB+）也必须正常结束，而不是阻塞到超时
    let (bin, noisy_args, slow_args): (PathBuf, Vec<OsString>, Vec<OsString>) = if cfg!(
        target_os = "windows"
    ) {
        (
            PathBuf::from("powershell.exe"),
            vec![
                os("-NoProfile"),
                os("-Command"),
                os("1..20000 | % { [Console]::Error.WriteLine('npm warn deprecated line ' + $_) }"),
            ],
            vec![
                os("-NoProfile"),
                os("-Command"),
                os("Start-Sleep -Seconds 30"),
            ],
        )
    } else {
        (
                PathBuf::from("sh"),
                vec![
                    os("-c"),
                    os("i=0; while [ $i -lt 20000 ]; do echo \"npm warn deprecated line $i\" >&2; i=$((i+1)); done"),
                ],
                vec![os("-c"), os("sleep 30")],
            )
    };
    let noisy = PmInvocation {
        bin: bin.clone(),
        args: noisy_args,
        envs: Vec::new(),
        manual: "npm install -g x@latest".into(),
    };
    run_pm_command(&noisy, Duration::from_secs(60))
        .await
        .expect("noisy command must complete");

    let slow = PmInvocation {
        bin,
        args: slow_args,
        envs: Vec::new(),
        manual: "npm install -g x@latest".into(),
    };
    let started = std::time::Instant::now();
    let err = run_pm_command(&slow, Duration::from_secs(1))
        .await
        .unwrap_err();
    assert!(err.contains("超时"));
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn locate_cli_shim_finds_prefix_and_bin_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path().join("prefix");
    let pkg_dir = if cfg!(target_os = "windows") {
        prefix.join("node_modules").join("opencode-ai")
    } else {
        prefix.join("lib").join("node_modules").join("opencode-ai")
    };
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let shim = if cfg!(target_os = "windows") {
        prefix.join("opencode.cmd")
    } else {
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        prefix.join("bin").join("opencode")
    };
    std::fs::write(&shim, b"").unwrap();
    assert_eq!(
        locate_cli_shim(&pkg_dir, "opencode-ai", "opencode"),
        Some(shim)
    );
    assert_eq!(locate_cli_shim(&pkg_dir, "opencode-ai", "missing"), None);
}

#[test]
fn cli_launch_rejects_unsafe_targets_and_quotes_for_each_shell() {
    assert!(CliLaunch::Command("codex".into()).validate().is_ok());
    assert!(CliLaunch::Command("codex & calc".into())
        .validate()
        .is_err());
    assert!(CliLaunch::Script(PathBuf::from("relative.cmd"))
        .validate()
        .is_err());

    let tmp = tempfile::tempdir().unwrap();
    let evil = tmp.path().join("a&calc.cmd");
    std::fs::write(&evil, b"").unwrap();
    assert!(CliLaunch::Script(evil).validate().is_err());
    let ok = tmp.path().join("with space").join("codex.cmd");
    std::fs::create_dir_all(ok.parent().unwrap()).unwrap();
    std::fs::write(&ok, b"").unwrap();
    assert!(CliLaunch::Script(ok).validate().is_ok());

    assert_eq!(posix_single_quote("/Users/o'neil"), r"'/Users/o'\''neil'");
    assert_eq!(
        applescript_string_escape(r#"cd '/a "b"' && 'c\d'"#),
        r#"cd '/a \"b\"' && 'c\\d'"#
    );
    assert_eq!(
        powershell_single_quote(r"C:\it's\x.cmd"),
        r"'C:\it''s\x.cmd'"
    );
}
