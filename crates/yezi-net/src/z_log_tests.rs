use super::*;

#[test]
fn converged_waterline_locked() {
    // 保留策略常量锁定，防止意外回退。
    assert_eq!(KEEP_DAYS, 14);
    assert_eq!(MAX_TOTAL_BYTES, 25 * 1024 * 1024);
    assert_eq!(MAX_SINGLE_FILE_BYTES, 5 * 1024 * 1024);
    assert_eq!(ROTATION_KEEP_COUNT, 5);
    // 脱敏基础能力不 panic（字符边界安全，含宽字符）。
    let out = redact("Bearer 汉字token测试 abc");
    assert!(out.contains("***"));
    assert!(!out.contains("汉字token测试"));
}

#[test]
fn test_redact_bearer() {
    let out = redact("call with Bearer abc123xyz ok");
    assert!(out.contains("Bearer ***"));
    assert!(!out.contains("abc123xyz"));
}

#[test]
fn test_redact_email_code_apikey() {
    let out = redact("contact user@example.com code=secret123 ok");
    assert!(out.contains("***@***"));
    assert!(!out.contains("user@example.com"));
    assert!(!out.contains("secret123"));
    let out2 = redact(r#"{"code":"abcd-1234","api_key":"sk-live-999"}"#);
    assert!(!out2.contains("abcd-1234"));
    assert!(!out2.contains("sk-live-999"));
    assert!(out2.contains("code"));
    let out3 = redact("device_code=DC-999 user_code=UC-111 api-key=AK-222");
    assert!(!out3.contains("DC-999"));
    assert!(!out3.contains("UC-111"));
    assert!(!out3.contains("AK-222"));
}

#[test]
fn test_redact_unicode_boundary_safe() {
    // 宽字符 + emoji 混合，截断/替换不断裂，不 panic。
    let s: String = "汉".repeat(200) + " user@test.com Bearer tok 汉😀";
    let out = redact(&s);
    assert!(out.contains("***@***"));
    assert!(out.contains("Bearer ***"));
    assert!(!out.contains("user@test.com"));
    // 切片仍为合法 UTF-8（chars 计数可遍历即不断裂）。
    assert!(out.chars().count() > 0);
}

#[test]
fn domain_tag_strips_all_workspace_crate_prefixes() {
    assert_eq!(domain_tag("yezi_net::mirror"), "network");
    assert_eq!(domain_tag("yezi_net::proxy::windows"), "network");
    assert_eq!(domain_tag("yezi_lib::window_size"), "app");
    assert_eq!(domain_tag("yezi_lib::z_log"), "app");
    assert_eq!(domain_tag("yezi_catalog::github::search"), "search");
    assert_eq!(domain_tag("yezi_catalog::launchpad"), "launchpad");
    assert_eq!(domain_tag("yezi_desktop::installer::download"), "download");
    assert_eq!(
        domain_tag("yezi_desktop::self_update::manifest"),
        "self_update"
    );
    assert_eq!(domain_tag("yezi_db::schema"), "app");
    assert_eq!(domain_tag("yezi_db::custom_apps"), "catalog");
    assert_eq!(domain_tag("yezi_scanner::scanner"), "scanner");
}

#[test]
fn test_level_override_parse() {
    // YEZI_LOG / RUST_LOG 覆盖解析锁定：双 cfg 分支共用。
    assert_eq!(parse_level_str("debug"), Some(log::LevelFilter::Debug));
    assert_eq!(
        parse_level_str("YEZI_LIB=DEBUG"),
        Some(log::LevelFilter::Debug)
    );
    assert_eq!(parse_level_str("warn"), Some(log::LevelFilter::Warn));
    assert_eq!(parse_level_str("off"), Some(log::LevelFilter::Off));
    assert_eq!(parse_level_str("nonsense"), None);
    // YEZI_LOG 优先于 RUST_LOG，非法值回退下一级或默认。
    assert_eq!(
        resolve_level_from(log::LevelFilter::Info, Some("warn"), Some("debug")),
        log::LevelFilter::Warn
    );
    assert_eq!(
        resolve_level_from(log::LevelFilter::Info, Some("bogus"), Some("error")),
        log::LevelFilter::Error
    );
    assert_eq!(
        resolve_level_from(log::LevelFilter::Info, None, None),
        log::LevelFilter::Info
    );
    // resolve 在任何环境下不 panic 且恒为合法级别。
    let lv = resolve_level(log::LevelFilter::Info);
    assert!(matches!(
        lv,
        log::LevelFilter::Trace
            | log::LevelFilter::Debug
            | log::LevelFilter::Info
            | log::LevelFilter::Warn
            | log::LevelFilter::Error
            | log::LevelFilter::Off
    ));
}

#[test]
fn test_redact_vscode_url_preserved() {
    let u1 = "https://api.github.com/repos/microsoft/vscode/releases/latest";
    let out1 = redact(u1);
    assert_eq!(out1, u1, "vscode path must stay verbatim");
    assert!(!out1.contains("***"));
    let u2 = "https://update.code.visualstudio.com/api/update/win32-x64/stable/latest";
    let out2 = redact(u2);
    assert_eq!(out2, u2, "visualstudio update path must stay verbatim");
    assert!(!out2.contains("***"));
    // 真正的键值仍需脱敏。
    let out3 = redact("fetch ok code=secret123 done");
    assert!(!out3.contains("secret123"));
    assert!(out3.contains("***"));
}

#[test]
fn test_domain_tags_trace_and_wide_event() {
    assert_eq!(short_level(log::Level::Info), "INF");
    assert_eq!(short_level(log::Level::Warn), "WRN");
    assert_eq!(short_level(log::Level::Error), "ERR");
    assert_eq!(short_level(log::Level::Debug), "DBG");

    assert_eq!(domain_tag("yezi_core::services::catalog_detail"), "detail");
    assert_eq!(domain_tag("yezi_core::services::updates_check"), "updater");
    assert_eq!(
        domain_tag("yezi_core::installer::downloader_http"),
        "download"
    );
    assert_eq!(domain_tag("yezi_core::mirror"), "network");
    assert_eq!(domain_tag("yezi_core::config"), "app");
    assert_eq!(domain_tag("yezi_core::release_assets"), "installer");
    assert_eq!(domain_tag("yezi_core::release_assets::rank"), "installer");
    assert_eq!(
        domain_tag("yezi_core::release_assets::context"),
        "installer"
    );
    assert_eq!(domain_tag("self_update"), "self_update");
    assert_eq!(domain_tag("yezi_core::self_update::verify"), "self_update");
    assert_eq!(
        domain_tag("yezi_core::self_update::manifest"),
        "self_update"
    );
    assert_eq!(domain_tag("i18n"), "app");
    assert_eq!(domain_tag("yezi"), "app");
    assert_eq!(domain_tag("single_instance"), "app");
    // Tauri 壳的 `webview:*` 前端目标与 `commands` 薄转发目标不登记专属领域。
    assert_ne!(domain_tag("webview:home"), "ui");
    assert_ne!(domain_tag("yezi_lib::commands::catalog_detail"), "detail");

    assert_eq!(new_session_id(), new_session_id());
    let t1 = new_trace_id();
    let t2 = new_trace_id();
    assert_eq!(t1.len(), 6);
    assert_ne!(t1, t2);

    let mut release_ev = WideEvent::new("detail", "fetch ok");
    release_ev.dev_enabled = false;
    release_ev
        .field("id", "kong/insomnia")
        .field("via", "network")
        .dev("rate", "56/60")
        .dev_url(
            "url",
            "https://api.github.com/repos/Kong/insomnia/releases/latest?token=abc",
        )
        .step("rel:200(10ms)")
        .step("repo:304(5ms)");
    let rel_line = release_ev.build_line();
    assert_eq!(rel_line, "fetch ok id=kong/insomnia via=network");

    let mut dev_ev = WideEvent::new("detail", "fetch ok");
    dev_ev.dev_enabled = true;
    dev_ev
        .field("id", "kong/insomnia")
        .field("via", "network")
        .dev("rate", "56/60")
        .dev_url(
            "url",
            "https://api.github.com/repos/Kong/insomnia/releases/latest?token=abc",
        )
        .step("rel:200(10ms)")
        .step("repo:304(5ms)");
    let dev_line = dev_ev.build_line();
    assert!(dev_line.contains("fetch ok id=kong/insomnia via=network"));
    assert!(dev_line.contains("rate=56/60"));
    assert!(dev_line
        .contains("url='https://api.github.com/repos/Kong/insomnia/releases/latest?token=***'"));
    assert!(dev_line.contains("steps=rel:200(10ms),repo:304(5ms)"));
}

#[test]
fn test_prune_expired_and_oversize() {
    let dir = std::env::temp_dir().join(format!("yezi-log-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    // 旧文件（mtime 改为 20 天前）
    let old = dir.join("old.log");
    std::fs::write(&old, b"old").unwrap();
    let twenty_days = std::time::Duration::from_secs(20 * 24 * 3600);
    let old_time = std::time::SystemTime::now() - twenty_days;
    let _ = set_mtime(&old, old_time);
    let fresh = dir.join("fresh.log");
    std::fs::write(&fresh, b"fresh").unwrap();
    prune_log_dir(&dir, KEEP_DAYS, MAX_TOTAL_BYTES);
    assert!(!old.exists());
    assert!(fresh.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_write_log_bundle_zip_redacts_logs() {
    use std::io::Read as _;
    let dir = std::env::temp_dir().join(format!(
        "yezi-log-bundle-test-{}-{}",
        std::process::id(),
        crate::now_secs()
    ));
    let log_dir = dir.join("logs");
    let out_zip = dir.join("picked").join("logs.zip");
    std::fs::create_dir_all(&log_dir).unwrap();
    std::fs::write(
        log_dir.join("app.log"),
        b"auth Bearer secret_tok email user@example.com\n",
    )
    .unwrap();
    std::fs::write(log_dir.join("ignored.json"), b"{\"skip\":true}").unwrap();

    let written = write_log_bundle_zip(&log_dir, &out_zip).unwrap();
    assert_eq!(written, out_zip);

    let file = std::fs::File::open(&out_zip).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    assert_eq!(
        archive.by_name("app.log").unwrap().compression(),
        zip::CompressionMethod::Deflated
    );
    assert!(archive.by_name("ignored.json").is_err());
    assert!(archive.by_name("README.txt").is_ok());
    let mut log_body = String::new();
    archive
        .by_name("app.log")
        .unwrap()
        .read_to_string(&mut log_body)
        .unwrap();
    assert!(log_body.contains("Bearer ***"));
    assert!(log_body.contains("***@***"));
    assert!(!log_body.contains("secret_tok"));
    assert!(!log_body.contains("user@example.com"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
fn set_mtime(path: &Path, t: std::time::SystemTime) -> std::io::Result<()> {
    let _ = (path, t);
    let f = std::fs::File::options().write(true).open(path)?;
    f.set_modified(t)
}

#[test]
fn test_resolve_default_log_dir_matches_os_and_channel() {
    let win = resolve_default_log_dir_for_os(
        "windows",
        "com.yezi.app.preview",
        Some(r"C:\Users\alice\AppData\Roaming"),
        None,
        None,
        None,
    );
    assert_eq!(
        win,
        PathBuf::from(r"C:\Users\alice\AppData\Roaming")
            .join("com.yezi.app.preview")
            .join("logs")
    );

    let mac = resolve_default_log_dir_for_os(
        "macos",
        "com.yezi.app.preview",
        None,
        None,
        Some("/Users/alice"),
        None,
    );
    assert_eq!(
        mac,
        PathBuf::from("/Users/alice/Library/Application Support/com.yezi.app.preview/logs")
    );

    let linux_xdg = resolve_default_log_dir_for_os(
        "linux",
        "com.yezi.app.preview",
        None,
        Some("/var/xdg"),
        Some("/home/alice"),
        None,
    );
    assert_eq!(
        linux_xdg,
        PathBuf::from("/var/xdg/com.yezi.app.preview/logs")
    );

    let linux_home = resolve_default_log_dir_for_os(
        "linux",
        "com.yezi.app.preview",
        None,
        None,
        Some("/home/alice"),
        None,
    );
    assert_eq!(
        linux_home,
        PathBuf::from("/home/alice/.config/com.yezi.app.preview/logs")
    );

    // 空标识回退到当前配置通道的有效标识（默认 preview -> com.yezi.app.preview）。
    let empty_fallback = resolve_default_log_dir("");
    let expected_id = crate::config::get_project_config()
        .app
        .effective_identifier();
    assert!(
        empty_fallback.to_string_lossy().contains(&expected_id),
        "expected {expected_id} in {}",
        empty_fallback.display()
    );
}

#[test]
fn test_standalone_line_format_and_redact() {
    let line = format_record_line(
        log::Level::Info,
        "yezi_core::services::catalog_sync",
        "sync ok Bearer tok_secret user@example.com code=abc123",
    );
    // 验证 `[YYYY-MM-DD HH:MM:SS][LVL][tag] body`
    assert!(line.starts_with('['));
    let ts_end = line.find(']').unwrap();
    let ts = &line[1..ts_end];
    assert_eq!(ts.len(), 19, "timestamp must be YYYY-MM-DD HH:MM:SS: {ts}");
    assert_eq!(&ts[4..5], "-");
    assert_eq!(&ts[7..8], "-");
    assert_eq!(&ts[10..11], " ");
    assert_eq!(&ts[13..14], ":");
    assert_eq!(&ts[16..17], ":");
    assert!(line[ts_end + 1..].starts_with("[INF][catalog] "));
    assert!(line.contains("Bearer ***"));
    assert!(line.contains("***@***"));
    assert!(!line.contains("tok_secret"));
    assert!(!line.contains("user@example.com"));
    assert!(!line.contains("abc123"));
}

#[test]
fn test_noisy_targets_filtered_to_warn() {
    use log::Log as _;
    let dir = tempfile::tempdir().unwrap();
    let (logger, _guard) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Debug, 1024, 2, false)
            .unwrap();

    for target in [
        "reqwest",
        "reqwest::connect",
        "hyper",
        "hyper_util::client",
        "h2",
        "rustls",
        "gpui",
        "gpui::platform",
        "blade",
        "blade_graphics::hal",
        "wgpu",
        "wgpu_core::device",
        "naga",
        "cosmic_text",
    ] {
        let info_meta = log::Metadata::builder()
            .level(log::Level::Info)
            .target(target)
            .build();
        let warn_meta = log::Metadata::builder()
            .level(log::Level::Warn)
            .target(target)
            .build();
        assert!(
            !logger.enabled(&info_meta),
            "{target} Info should be filtered"
        );
        assert!(logger.enabled(&warn_meta), "{target} Warn should pass");
    }

    let app_dbg = log::Metadata::builder()
        .level(log::Level::Debug)
        .target("yezi_core::services::catalog_sync")
        .build();
    assert!(logger.enabled(&app_dbg));

    let (info_logger, _g2) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Info, 1024, 2, false)
            .unwrap();
    assert!(!info_logger.enabled(&app_dbg));
}

#[test]
fn test_rotation_at_single_file_limit_and_keep_count() {
    let dir = tempfile::tempdir().unwrap();
    let (logger, guard) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Info, 220, 3, false)
            .unwrap();

    for i in 0..18 {
        logger.write_formatted(
            log::Level::Info,
            "yezi_core::services::catalog_sync",
            &format!("entry-{i:02} payload-padding-to-exceed-limit"),
        );
    }
    guard.flush();

    let active = dir.path().join("yezi.log");
    assert!(active.is_file());
    assert!(active.metadata().unwrap().len() <= 220);

    for idx in 1..=3 {
        let slice = dir.path().join(format!("yezi.log.{idx}"));
        assert!(slice.is_file(), "expected slice yezi.log.{idx}");
        assert!(slice.metadata().unwrap().len() <= 220);
    }
    assert!(
        !dir.path().join("yezi.log.4").exists(),
        "archived slice count must not exceed rotation_keep_count=3"
    );

    let newest_body = std::fs::read_to_string(&active).unwrap();
    let slice1_body = std::fs::read_to_string(dir.path().join("yezi.log.1")).unwrap();
    let slice3_body = std::fs::read_to_string(dir.path().join("yezi.log.3")).unwrap();
    assert!(newest_body.contains("entry-17"));
    assert_ne!(slice1_body, slice3_body);
}

#[test]
fn test_prune_total_bytes_and_rotated_slices() {
    let dir = tempfile::tempdir().unwrap();
    let now = std::time::SystemTime::now();
    let payload = "x".repeat(120);

    let s3 = dir.path().join("yezi.log.3");
    let s2 = dir.path().join("yezi.log.2");
    let s1 = dir.path().join("yezi.log.1");
    let active = dir.path().join("yezi.log");
    let keep_zip = dir.path().join("keep.zip");
    let keep_json = dir.path().join("notes.json");

    for (p, age_secs) in [(&s3, 400u64), (&s2, 300), (&s1, 200), (&active, 100)] {
        std::fs::write(p, &payload).unwrap();
        let _ = set_mtime(p, now - std::time::Duration::from_secs(age_secs));
    }
    std::fs::write(&keep_zip, b"zip-bytes").unwrap();
    std::fs::write(&keep_json, b"{}").unwrap();

    // 4 个文件共 480B，限制 250B：最旧的 .3 与 .2 被删除，.1 与 yezi.log 保留。
    prune_log_dir(dir.path(), KEEP_DAYS, 250);
    assert!(!s3.exists());
    assert!(!s2.exists());
    assert!(s1.exists());
    assert!(active.exists());
    assert!(keep_zip.exists());
    assert!(keep_json.exists());
}

#[test]
fn test_log_dir_and_export_log_bundle_includes_rotated_and_redacts() {
    use std::io::Read as _;

    let dir = tempfile::tempdir().unwrap();
    let paths = crate::RuntimePaths {
        data_dir: dir.path().to_path_buf(),
        log_dir: dir.path().join("nested").join("logs"),
        cache_dir: dir.path().join("cache"),
    };
    let resolved = log_dir(&paths);
    assert_eq!(resolved, paths.log_dir);
    assert!(resolved.is_dir());

    std::fs::write(
        resolved.join("yezi.log"),
        b"[2026-01-01 00:00:00][INF][oauth] token secret_tok\n",
    )
    .unwrap();
    std::fs::write(
        resolved.join("yezi.log.1"),
        b"[2026-01-01 00:00:00][INF][app] mail alice@example.com code=c123\n",
    )
    .unwrap();
    std::fs::write(resolved.join("ignored.json"), b"{\"skip\":true}").unwrap();

    let dest = dir.path().join("out").join("bundle.zip");
    let out = export_log_bundle_raw(&resolved, &dest).unwrap();
    assert_eq!(out, dest);

    let file = std::fs::File::open(&dest).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    assert!(archive.by_name("ignored.json").is_err());

    let mut active_txt = String::new();
    archive
        .by_name("yezi.log")
        .unwrap()
        .read_to_string(&mut active_txt)
        .unwrap();
    assert!(active_txt.contains("token ***"));
    assert!(!active_txt.contains("secret_tok"));

    let mut rotated_txt = String::new();
    archive
        .by_name("yezi.log.1")
        .unwrap()
        .read_to_string(&mut rotated_txt)
        .unwrap();
    assert!(rotated_txt.contains("***@***"));
    assert!(!rotated_txt.contains("alice@example.com"));
    assert!(!rotated_txt.contains("c123"));
}

#[test]
fn test_init_standalone_writes_and_reinit_returns_err() {
    let dir1 = tempfile::tempdir().unwrap();
    let dir2 = tempfile::tempdir().unwrap();

    // INFO 脱敏断言不依赖进程的 YEZI_LOG 或 RUST_LOG。
    let guard = init_standalone_with_level(dir1.path(), log::LevelFilter::Info).unwrap();
    log::info!(
        target: "yezi_core::services::catalog_sync",
        "sync ok Bearer tok_live alice@example.com"
    );
    log::info!(target: "reqwest::connect", "noisy reqwest info");
    log::warn!(target: "gpui", "gpui warn visible");
    guard.flush();

    let body = std::fs::read_to_string(dir1.path().join("yezi.log")).unwrap();
    assert!(body.contains("[INF][catalog] sync ok Bearer *** ***@***"));
    assert!(!body.contains("tok_live"));
    assert!(!body.contains("alice@example.com"));
    assert!(!body.contains("noisy reqwest info"));
    assert!(body.contains("[WRN][gpui] gpui warn visible"));

    let err = init_standalone(dir2.path()).unwrap_err();
    assert!(matches!(err, LogInitError::AlreadyInitialized));
    assert!(!dir2.path().join("yezi.log").exists());
}

#[test]
fn test_is_log_file_path_only_matches_log_and_log_bak() {
    for ok in ["yezi.log", "yezi.log.bak", "yezi.log.3", "OLD.LOG"] {
        assert!(is_log_file_path(Path::new(ok)), "{ok} should be a log file");
    }
    for bad in [
        "yezi.db.bak",
        "config.toml.bak",
        "bundle.zip",
        "notes.txt",
        "yezi.db",
    ] {
        assert!(
            !is_log_file_path(Path::new(bad)),
            "{bad} must not be pruned or bundled"
        );
    }
}

#[test]
fn test_rotation_failure_keeps_unarchived_log_instead_of_truncating() {
    let dir = tempfile::tempdir().unwrap();
    // 以非空目录占据 `yezi.log.1`，使归档 rename 必然失败。
    let blocker = dir.path().join("yezi.log.1");
    std::fs::create_dir_all(&blocker).unwrap();
    std::fs::write(blocker.join("keep"), b"x").unwrap();

    let (logger, guard) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Info, 200, 2, false)
            .unwrap();
    for i in 0..10 {
        logger.write_formatted(
            log::Level::Info,
            "app",
            &format!("entry-{i:02} payload-padding-to-exceed-limit"),
        );
    }
    guard.flush();

    let body = std::fs::read_to_string(dir.path().join("yezi.log")).unwrap();
    assert!(
        body.contains("entry-00"),
        "failed archive must not truncate"
    );
    assert!(body.contains("entry-09"));
}

#[test]
fn test_missing_file_handle_is_reopened_on_next_write() {
    let dir = tempfile::tempdir().unwrap();
    let (logger, guard) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Info, 1024, 2, false)
            .unwrap();
    logger.inner.lock().unwrap().file = None;
    logger.write_formatted(log::Level::Info, "app", "after-reopen");
    guard.flush();
    let body = std::fs::read_to_string(dir.path().join("yezi.log")).unwrap();
    assert!(body.contains("after-reopen"));
}

#[test]
fn test_export_readme_uses_runtime_logging_config() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("yezi.log"),
        b"line
",
    )
    .unwrap();
    let out = dir.path().join("bundle.zip");
    write_log_bundle_zip(dir.path(), &out).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut readme = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("README.txt").unwrap(), &mut readme)
        .unwrap();
    let (keep_days, max_total_bytes) = effective_retention();
    assert!(readme.contains(&format!("keep_days={keep_days}")));
    assert!(readme.contains(&format!("max_total_bytes={max_total_bytes}")));
}

#[test]
fn public_logs_never_keep_an_approval_ticket() {
    let msg = "phase detail\ninstall-approval: value-not-for-output\nuseful cause";
    let shown = super::redact(msg);
    assert!(shown.contains("phase detail") && shown.contains("useful cause"));
    assert!(!shown.contains("install-approval") && !shown.contains("value-not-for-output"));
}

#[test]
fn actual_shell_diagnostic_log_and_export_keep_the_reason_but_not_the_approval() {
    use log::Log;
    let dir = tempfile::tempdir().unwrap();
    let (logger, guard) =
        StandaloneLogger::new_with_limits(dir.path(), log::LevelFilter::Info, 8_192, 2, false)
            .unwrap();
    let token = "a".repeat(64);
    for target in ["yezi_tauri::commands", "yezi_gpui::stores"] {
        logger.log(
            &log::Record::builder()
                .level(log::Level::Error)
                .target(target)
                .args(format_args!(
                    "installer handoff: useful reason\ninstall-approval:{token}"
                ))
                .build(),
        );
    }
    guard.flush();
    let saved = std::fs::read_to_string(dir.path().join(ACTIVE_LOG_FILE_NAME)).unwrap();
    assert_eq!(saved.matches("useful reason").count(), 2);
    assert!(!saved.contains(&token) && !saved.contains("install-approval"));
    let out = tempfile::tempdir().unwrap();
    let bundle = write_log_bundle_zip(dir.path(), &out.path().join("logs.zip")).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(bundle).unwrap()).unwrap();
    let mut logged = false;
    for i in 0..zip.len() {
        use std::io::Read;
        let mut entry = zip.by_index(i).unwrap();
        let mut contents = String::new();
        entry.read_to_string(&mut contents).unwrap();
        assert!(!contents.contains(&token));
        logged |= contents.contains("useful reason");
    }
    assert!(logged);
}
