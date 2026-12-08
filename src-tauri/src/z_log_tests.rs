use super::*;

#[test]
fn converged_waterline_locked() {
    // 收敛水位线锁定：保留策略常量达标后锁定，防回退（零 prod 改动）。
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

    assert_eq!(domain_tag("webview:home"), "ui");
    assert_eq!(domain_tag("yezi_lib::commands::catalog_detail"), "detail");
    assert_eq!(domain_tag("yezi_lib::commands::updates_check"), "updater");
    assert_eq!(
        domain_tag("yezi_lib::installer::downloader_http"),
        "download"
    );
    assert_eq!(domain_tag("yezi_lib::mirror"), "network");
    assert_eq!(domain_tag("yezi_lib::config"), "app");
    assert_eq!(domain_tag("yezi_lib::release_assets"), "installer");
    assert_eq!(domain_tag("yezi_lib::release_assets::rank"), "installer");
    assert_eq!(domain_tag("yezi_lib::release_assets::context"), "installer");

    assert_eq!(
        resolve_webview_tag_and_body("[trends] board=daily error"),
        ("trends", "", "board=daily error")
    );
    assert_eq!(
        resolve_webview_tag_and_body("[onerror] boom @a.ts:1:1"),
        ("ui", "onerror ", "boom @a.ts:1:1")
    );
    assert_eq!(
        resolve_webview_tag_and_body("[unhandledrejection] rejected"),
        ("ui", "unhandledrejection ", "rejected")
    );
    assert_eq!(
        resolve_webview_tag_and_body("[ipc-args] snake_case key"),
        ("ui", "ipc-args ", "snake_case key")
    );
    assert_eq!(
        resolve_webview_tag_and_body("render crash: oops"),
        ("ui", "", "render crash: oops")
    );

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
    // 新文件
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
    assert_eq!(written, out_zip.to_string_lossy());

    let file = std::fs::File::open(&out_zip).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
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

#[test]
fn get_log_dir_points_to_logs_under_app_config_dir() {
    let dir = get_log_dir();
    assert_eq!(dir, crate::get_app_config_dir().join("logs"));
}

#[cfg(test)]
fn set_mtime(path: &Path, t: std::time::SystemTime) -> std::io::Result<()> {
    // 无额外依赖：用 filetime 思路退化为不改时间时跳过断言？此处通过 touch 循环等待不可靠，
    // 改用直接覆写 atime/mtime 需要 libc；简化：若平台不支持则仅验证 prune 不误删新文件。
    let _ = (path, t);
    // 尝试通过 `std::fs::File::set_modified`（Rust 1.75+ 稳定）
    let f = std::fs::File::options().write(true).open(path)?;
    f.set_modified(t)
}
