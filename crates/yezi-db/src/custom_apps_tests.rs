use super::*;
use std::collections::HashMap;

fn draft_item(id: &str, owner: &str, repo: &str) -> CatalogItem {
    CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: "Demo App".to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: yezi_model::github_meta::DEFAULT_ICON_BG.to_string(),
        description: "本地自维护草稿".to_string(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v0.1.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 0,
        forks: 0,
        is_verified: false,
        homepage: Some("https://example.com/demo".to_string()),
        identifiers: HashMap::new(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec!["windows".to_string()],
    }
}

fn strict_gate() -> LicenseGateConfig {
    LicenseGateConfig::default()
}

fn disabled_gate() -> LicenseGateConfig {
    LicenseGateConfig {
        enabled: false,
        allowed: Vec::new(),
    }
}

fn subset_gate() -> LicenseGateConfig {
    LicenseGateConfig {
        enabled: true,
        allowed: vec!["MIT".to_string()],
    }
}

#[test]
fn gate_disabled_permits_nonempty_license() {
    // 门禁关闭：放行任意非空 license（仅本地，WARN 审计），空仍拒绝。
    let mut item = draft_item("o/r", "o", "r");
    item.license = "OpenSource".to_string();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &disabled_gate()).is_ok());
    item.license = "  ".to_string();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &disabled_gate()).is_err());
}

#[test]
fn gate_custom_subset_restricts_range() {
    // 自定义子集：MIT 放行，GPL-3.0 与 OpenSource 同拒。
    let mut item = draft_item("o/r", "o", "r");
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &subset_gate()).is_ok());
    item.license = "GPL-3.0".to_string();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &subset_gate()).is_err());
    item.license = "OpenSource".to_string();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &subset_gate()).is_err());
}

#[test]
fn resolve_license_gate_reads_compile_time_config() {
    // 门禁配置与 config/yezi.toml 基线保持一致。
    let gate = resolve_license_gate();
    let expected = yezi_model::runtime_policy::get_db_runtime_policy().license_gate;
    assert_eq!(gate.enabled, expected.enabled);
    assert_eq!(gate.allowed, expected.allowed);
    if gate.enabled {
        assert!(!gate.allowed.is_empty());
    }
}

#[test]
fn validate_accepts_canonical_draft() {
    assert_eq!(
        validate_custom_item(
            &draft_item("o/r", "o", "r"),
            ValidateMode::SubmitStrict,
            &strict_gate()
        )
        .as_deref(),
        Ok("o/r")
    );
}

#[test]
fn validate_rejects_forge_prefixed_id_github_only() {
    // 草稿箱仅支持 GitHub owner/repo，forge 前缀 id（含冒号）两档同拒。
    let item = draft_item("codeberg:o/r", "O", "R");
    for mode in [ValidateMode::DraftLenient, ValidateMode::SubmitStrict] {
        let err = validate_custom_item(&item, mode, &strict_gate())
            .expect_err("forge id must be rejected");
        assert!(
            err.contains("仅支持 GitHub owner/repo"),
            "unexpected reason: {err}"
        );
    }
    // 非 canonical（大写）forge id 同样拒绝（先命中 GitHub-only 门禁）。
    let upper = draft_item("Codeberg:O/R", "O", "R");
    assert!(validate_custom_item(&upper, ValidateMode::SubmitStrict, &strict_gate()).is_err());
}

#[test]
fn validate_rejects_non_canonical_and_mismatched_id() {
    // 大写 id 非 canonical（两档同拒：身份不可错）。
    assert!(validate_custom_item(
        &draft_item("O/R", "o", "r"),
        ValidateMode::DraftLenient,
        &strict_gate()
    )
    .is_err());
    assert!(validate_custom_item(
        &draft_item("O/R", "o", "r"),
        ValidateMode::SubmitStrict,
        &strict_gate()
    )
    .is_err());
    // id 与 owner/repo 脱节（两档同拒）。
    assert!(validate_custom_item(
        &draft_item("o/other", "o", "r"),
        ValidateMode::DraftLenient,
        &strict_gate()
    )
    .is_err());
    assert!(validate_custom_item(
        &draft_item("o/other", "o", "r"),
        ValidateMode::SubmitStrict,
        &strict_gate()
    )
    .is_err());
    // 未知标识（两档同拒）。
    assert!(validate_custom_item(
        &draft_item("nope", "o", "r"),
        ValidateMode::SubmitStrict,
        &strict_gate()
    )
    .is_err());
}

#[test]
fn validate_rejects_missing_required_fields() {
    let mut item = draft_item("o/r", "o", "r");
    item.name = "  ".to_string();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
    let mut item = draft_item("o/r", "o", "r");
    item.description = String::new();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
    let mut item = draft_item("o/r", "o", "r");
    item.category = String::new();
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
    let mut item = draft_item("o/r", "o", "r");
    item.homepage = None;
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
    let mut item = draft_item("o/r", "o", "r");
    item.homepage = Some("example.com/no-scheme".to_string());
    assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
}

#[test]
fn validate_category_whitelist() {
    let mut item = draft_item("o/r", "o", "r");
    item.name = "Demo".to_string();
    item.description = "A demo tool".to_string();
    item.homepage = Some("https://example.com".to_string());
    item.license = "MIT".to_string();

    // 任意自定义分类在 draft 档放行
    item.category = "arbitrary_custom".to_string();
    assert!(validate_custom_item(&item, ValidateMode::DraftLenient, &strict_gate()).is_ok());

    // 非官方分类在 submit 档与 collect 档均被拒绝
    let submit_err = validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate())
        .expect_err("should reject arbitrary category in submit mode");
    assert!(submit_err.starts_with("功能分类"));
    assert!(submit_err.contains("arbitrary_custom"));

    let collect_err = validate_custom_item(&item, ValidateMode::CollectStrict, &strict_gate())
        .expect_err("should reject arbitrary category in collect mode");
    assert!(collect_err.starts_with("功能分类"));

    // 10 个官方分类在 submit 档与 collect 档均放行
    for cat in OFFICIAL_CATEGORIES {
        item.category = cat.to_string();
        assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_ok());
        assert!(validate_custom_item(&item, ValidateMode::CollectStrict, &strict_gate()).is_ok());
    }
}

#[test]
fn validate_rejects_non_osi_license() {
    for bad in [
        "CC-BY-4.0",
        "Unknown",
        "unknown",
        "FLOSS",
        "NOASSERTION",
        "",
        "Proprietary",
    ] {
        let mut item = draft_item("o/r", "o", "r");
        item.license = bad.to_string();
        assert!(
            validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err(),
            "license={bad} must be rejected"
        );
    }
    // OSI 常见形态放行（含小写与 `+` 后缀归一）。
    for good in [
        "MIT",
        "mit",
        "Apache-2.0",
        "GPL-3.0",
        "GPL-3.0+",
        "AGPL-3.0",
        "MPL-2.0",
        "Unlicense",
    ] {
        let mut item = draft_item("o/r", "o", "r");
        item.license = good.to_string();
        assert!(
            validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_ok(),
            "license={good} must be accepted"
        );
    }
}

#[test]
fn draft_lenient_tolerates_placeholders_but_keeps_identity() {
    for placeholder in [
        "",
        "OpenSource",
        "opensource",
        "NOASSERTION",
        "Unknown",
        "Proprietary",
    ] {
        let mut item = draft_item("o/r", "o", "r");
        item.license = placeholder.to_string();
        item.homepage = None;
        item.name = String::new();
        assert_eq!(
            validate_custom_item(&item, ValidateMode::DraftLenient, &strict_gate()).as_deref(),
            Ok("o/r"),
            "license={placeholder} must pass draft-lenient",
        );
        assert!(
            validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err(),
            "license={placeholder} must fail submit-strict",
        );
    }
}

#[test]
fn submit_strict_rejects_opensource_accepts_mit() {
    // 验收三元组：draft 存 OpenSource 通过、submit 同值拒绝、Submit MIT 通过。
    let mut opensource = draft_item("o/r", "o", "r");
    opensource.license = "OpenSource".to_string();
    assert!(validate_custom_item(&opensource, ValidateMode::DraftLenient, &strict_gate()).is_ok());
    let err = validate_custom_item(&opensource, ValidateMode::SubmitStrict, &strict_gate())
        .expect_err("OpenSource must fail submit-strict");
    assert!(err.contains("OSI"), "unexpected reason: {err}");
    let mit = draft_item("o/r", "o", "r");
    assert!(validate_custom_item(&mit, ValidateMode::SubmitStrict, &strict_gate()).is_ok());
}

#[test]
fn draft_transition_keeps_validation_and_storage_errors_distinct() {
    let db = Database::open_in_memory().unwrap();
    let bad_url = db
        .mark_custom_app_submitted("", "http://example.com")
        .unwrap_err();
    assert!(matches!(bad_url, MarkSubmittedError::Invalid(ref reason)
        if reason == "提交链接 pr_url 必须为 https 链接"));
    let original = db
        .upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.conn
        .execute_batch(
            "CREATE TRIGGER refuse_collect BEFORE UPDATE ON custom_apps
             WHEN NEW.status = 'collected' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    assert!(matches!(
        db.mark_custom_app_collected(" o/r "),
        Err(MarkCollectedError::Db(_))
    ));
    let unchanged = db.get_custom_app("o/r").unwrap().unwrap();
    assert_eq!(unchanged.status, CUSTOM_APP_STATUS_DRAFT);
    assert_eq!(unchanged.version_token, original.version_token);
}

#[test]
fn mark_submitted_enforces_submit_strict() {
    // 占位 license 草稿可暂存（lenient），但收录/提交均被拦；补真实 SPDX 后收录再提交放行。
    let db = Database::open_in_memory().unwrap();
    let mut placeholder = draft_item("o/r", "o", "r");
    placeholder.license = "OpenSource".to_string();
    assert!(validate_custom_item(&placeholder, ValidateMode::DraftLenient, &strict_gate()).is_ok());
    db.upsert_custom_app_payload(&placeholder).unwrap();
    // 草稿直交提交被门禁拦（先收录）。
    let gate_err = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .expect_err("draft must be gated before submit");
    assert_eq!(gate_err.to_string(), "须先收录进本地再提交 Issue");
    // 占位 license 同样过不了收录档。
    assert!(db.mark_custom_app_collected("o/r").is_err());

    let fixed = draft_item("o/r", "o", "r");
    db.upsert_custom_app_payload(&fixed).unwrap();
    // 收录后提交放行（提交档二次校验同口径）。
    db.mark_custom_app_collected("o/r").unwrap();
    let submitted = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    assert_eq!(submitted.status, CUSTOM_APP_STATUS_SUBMITTED);
}

#[test]
fn mark_submitted_requires_collected_gate() {
    // 门禁：draft 直交提交走收录门禁；已提交二次提交明确拒绝（只读）。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    let err = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .expect_err("draft must be gated");
    assert_eq!(err.to_string(), "须先收录进本地再提交 Issue");

    db.mark_custom_app_collected("o/r").unwrap();
    db.mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    // 已提交行不可重复提交（只读，明确文案）。
    let again = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/2")
        .expect_err("submitted must stay read-only");
    assert_eq!(again.to_string(), "已提交行不可重复提交: o/r");
}

#[test]
fn legacy_draft_version_upgrade_rolls_back_if_backfill_fails() {
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.conn
        .execute_batch(
            "DROP TRIGGER custom_apps_insert_version;
         DROP TRIGGER custom_apps_update_version;
         ALTER TABLE custom_apps DROP COLUMN version_token;
         CREATE TRIGGER refuse_backfill BEFORE UPDATE ON custom_apps
         BEGIN SELECT RAISE(ABORT, 'backfill failed'); END;",
        )
        .unwrap();
    assert!(db
        .init_schema()
        .unwrap_err()
        .to_string()
        .contains("backfill failed"));
    assert!(!db
        .record_exists(
            "SELECT 1 FROM pragma_table_info('custom_apps') WHERE name='version_token'",
            [],
        )
        .unwrap());
    db.conn
        .execute_batch("DROP TRIGGER refuse_backfill")
        .unwrap();
    db.init_schema().unwrap();
    assert!(!db
        .get_custom_app("o/r")
        .unwrap()
        .unwrap()
        .version_token
        .is_empty());
}

#[test]
fn legacy_draft_version_upgrade_serializes_openers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    {
        let db = Database::open(&path).unwrap();
        db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
            .unwrap();
        db.conn
            .execute_batch(
                "DROP TRIGGER custom_apps_insert_version;
             DROP TRIGGER custom_apps_update_version;
             ALTER TABLE custom_apps DROP COLUMN version_token;",
            )
            .unwrap();
    }
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let open = || {
            let mut conn = rusqlite::Connection::open(&path).unwrap();
            conn.trace(Some(|sql| {
                // 放大检查到补列之间的并发窗口，让另一个连接也有机会检查旧表。
                if sql.starts_with("ALTER TABLE custom_apps ADD COLUMN version_token") {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }));
            start.wait();
            let db = Database::open_connection(conn).unwrap();
            db.get_custom_app("o/r").unwrap().unwrap().version_token
        };
        let other = scope.spawn(open);
        let token = open();
        assert!(!token.is_empty());
        assert_eq!(other.join().unwrap(), token);
    });
}

#[test]
fn legacy_draft_gets_stable_version_until_content_or_status_changes() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE custom_apps (
            id TEXT PRIMARY KEY, payload_json TEXT NOT NULL, status TEXT NOT NULL, pr_url TEXT,
            created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, archived INTEGER NOT NULL
        );",
    )
    .unwrap();
    let item = draft_item("o/r", "o", "r");
    conn.execute(
        "INSERT INTO custom_apps VALUES ('o/r', ?1, 'draft', NULL, 1, 2, 0)",
        [serde_json::to_string(&item).unwrap()],
    )
    .unwrap();
    let db = Database::from_connection(conn);
    db.init_schema().unwrap();
    let old = db.get_custom_app("o/r").unwrap().unwrap();
    assert!(!old.version_token.is_empty());
    assert_eq!(old.updated_at, 2);
    db.init_schema().unwrap();
    assert_eq!(
        db.list_custom_apps(true).unwrap()[0].version_token,
        old.version_token
    );
    let updated = db.upsert_custom_app_payload(&item).unwrap();
    assert!(!db.delete_custom_app("o/r", &old.version_token).unwrap());
    let collected = db.mark_custom_app_collected("o/r").unwrap();
    assert!(!db.delete_custom_app("o/r", &updated.version_token).unwrap());
    assert!(db
        .delete_custom_app("o/r", &collected.version_token)
        .unwrap());
}

#[test]
fn stale_delete_preserves_archived_draft() {
    let db = Database::open_in_memory().unwrap();
    let draft = db
        .upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.retire_custom_apps_on_sync(&["o/r".to_string()]).unwrap();
    assert!(db.get_custom_app("o/r").unwrap().unwrap().archived);
    assert!(!db.delete_custom_app("o/r", &draft.version_token).unwrap());
}

#[test]
fn editor_request_requires_a_version() {
    assert!(serde_json::from_str::<DraftWrite>(r#""edit""#).is_err());
    assert!(matches!(
        serde_json::from_str::<DraftWrite>(r#"{"edit":"row-version"}"#).unwrap(),
        DraftWrite::Edit(version) if version == "row-version"
    ));
}

#[test]
fn stale_editor_cannot_overwrite_same_id_after_recreation() {
    let db = Database::open_in_memory().unwrap();
    let mut item = draft_item("o/r", "o", "r");
    let old = db.upsert_custom_app_payload(&item).unwrap();
    assert!(db.delete_custom_app("o/r", &old.version_token).unwrap());
    item.name = "replacement".into();
    db.upsert_custom_app_payload(&item).unwrap();
    assert!(db
        .write_editor_payload(old.item, DraftWrite::Edit(old.version_token))
        .is_err());
    assert_eq!(
        db.get_custom_app("o/r").unwrap().unwrap().item.name,
        "replacement"
    );
}

#[test]
fn stale_delete_preserves_recreated_draft() {
    let db = Database::open_in_memory().unwrap();
    let item = draft_item("o/r", "o", "r");
    let draft = db.upsert_custom_app_payload(&item).unwrap();
    assert!(db.delete_custom_app("o/r", &draft.version_token).unwrap());
    db.upsert_custom_app_payload(&item).unwrap();
    assert!(!db.delete_custom_app("o/r", &draft.version_token).unwrap());
}

#[test]
fn submitted_deletable_unless_archived() {
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.mark_custom_app_collected("o/r").unwrap();
    let submitted = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    assert_eq!(submitted.status, CUSTOM_APP_STATUS_SUBMITTED);
    // 查询透出 status/pr_url（无需新增轮询）。
    let fetched = db.get_custom_app("o/r").unwrap().unwrap();
    assert_eq!(fetched.status, CUSTOM_APP_STATUS_SUBMITTED);
    assert_eq!(
        fetched.pr_url.as_deref(),
        Some("https://github.com/x/y/pull/1")
    );
    assert!(db.delete_custom_app("o/r", &fetched.version_token).unwrap());
    assert!(db.get_custom_app("o/r").unwrap().is_none());

    db.upsert_custom_app_payload(&draft_item("o/s", "o", "s"))
        .unwrap();
    db.mark_custom_app_collected("o/s").unwrap();
    db.mark_custom_app_submitted("o/s", "https://github.com/x/y/pull/1")
        .unwrap();
    db.replace_catalog_apps(&[draft_item("o/s", "o", "s")])
        .unwrap();
    db.retire_custom_apps_on_sync(&["o/s".to_string()]).unwrap();
    let archived = db.get_custom_app("o/s").unwrap().unwrap();
    assert!(archived.archived);
    assert_eq!(archived.status, CUSTOM_APP_STATUS_SUBMITTED);
    assert!(!db
        .delete_custom_app("o/s", &archived.version_token)
        .unwrap());
    assert!(!archived.can_delete_archive);
    db.replace_catalog_apps(&[]).unwrap();
    let removed = db.get_custom_app("o/s").unwrap().unwrap();
    assert!(removed.can_delete_archive);
    db.replace_catalog_apps(&[draft_item("o/s", "o", "s")])
        .unwrap();
    assert!(!db.delete_custom_app("o/s", &removed.version_token).unwrap());
    db.replace_catalog_apps(&[]).unwrap();
    assert!(db.delete_custom_app("o/s", &removed.version_token).unwrap());
    assert!(db
        .write_editor_payload(removed.item, super::DraftWrite::Create)
        .is_ok());
}

#[test]
fn submitted_second_mark_and_recollect_blocked() {
    // 二次提交/重收录硬拦，明确文案。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.mark_custom_app_collected("o/r").unwrap();
    db.mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    let again = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/2")
        .expect_err("second submit must be blocked");
    assert!(
        again.to_string().contains("已提交行不可重复提交"),
        "unexpected: {again}"
    );
    let recollect = db
        .mark_custom_app_collected("o/r")
        .expect_err("recollect submitted must be blocked");
    assert!(
        recollect.to_string().contains("已提交行不可重复收录"),
        "unexpected: {recollect}"
    );
    // same truth, same gate.
    assert!(db.mark_custom_app_collected("o/r").is_err());
}

#[test]
fn crud_roundtrip_keeps_status_on_resave() {
    let db = Database::open_in_memory().unwrap();
    assert!(db.list_custom_apps(false).unwrap().is_empty());

    let saved = db
        .upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    assert_eq!(saved.id, "o/r");
    assert_eq!(saved.status, CUSTOM_APP_STATUS_DRAFT);
    assert!(!saved.archived);

    // 收录后提交：二次暂存仅刷新 payload，不动 status。
    db.mark_custom_app_collected("o/r").unwrap();
    // 非法 pr_url 在收录态即拒绝。
    assert!(db.mark_custom_app_submitted("o/r", "not-a-url").is_err());
    assert!(db.mark_custom_app_submitted("o/r", "").is_err());
    db.mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    let mut v2 = draft_item("o/r", "o", "r");
    v2.description = "更新后的描述".to_string();
    let resaved = db.upsert_custom_app_payload(&v2).unwrap();
    assert_eq!(resaved.status, CUSTOM_APP_STATUS_SUBMITTED);
    assert_eq!(
        resaved.pr_url.as_deref(),
        Some("https://github.com/x/y/pull/1")
    );
    assert_eq!(resaved.item.description, "更新后的描述");

    assert!(db.delete_custom_app("o/r", &resaved.version_token).unwrap());
    assert!(!db.delete_custom_app("o/r", &resaved.version_token).unwrap());
    assert!(db.get_custom_app("o/r").unwrap().is_none());
}

#[test]
fn retire_on_sync_archives_only_hits() {
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/hit", "o", "hit"))
        .unwrap();
    db.upsert_custom_app_payload(&draft_item("o/miss", "o", "miss"))
        .unwrap();
    // submitted 未归档行同样命中归档（转正按 remote_ids 命中）。
    db.upsert_custom_app_payload(&draft_item("o/sub", "o", "sub"))
        .unwrap();
    db.mark_custom_app_collected("o/sub").unwrap();
    db.mark_custom_app_submitted("o/sub", "https://github.com/x/y/pull/1")
        .unwrap();

    // 大小写漂移的远端 id 同样命中（归一后比对）。
    let retired = db
        .retire_custom_apps_on_sync(&["O/Hit".to_string(), "o/other".to_string()])
        .unwrap();
    assert_eq!(retired, vec!["o/hit"]);

    // 默认列表只含未归档行，带 include_archived=true 参数可见归档行且 archived=true。
    let visible: Vec<String> = db
        .list_custom_apps(false)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert!(visible.contains(&"o/miss".to_string()));
    assert!(visible.contains(&"o/sub".to_string()));
    let all = db.list_custom_apps(true).unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.iter().find(|e| e.id == "o/hit").unwrap().archived);
    // submitted 未归档行命中远端即归档，status/pr_url 保留可查。
    let sub_retired = db
        .retire_custom_apps_on_sync(&["o/sub".to_string()])
        .unwrap();
    assert_eq!(sub_retired, vec!["o/sub"]);
    let sub_archived = db.get_custom_app("o/sub").unwrap().unwrap();
    assert!(sub_archived.archived);
    assert_eq!(sub_archived.status, CUSTOM_APP_STATUS_SUBMITTED);

    assert!(db
        .mark_custom_app_submitted("o/hit", "https://github.com/x/y/pull/2")
        .is_err());
    assert!(db
        .mark_custom_app_submitted("o/sub", "https://github.com/x/y/pull/2")
        .is_err());
    // 空远端集合直接空回，不触库。
    assert!(db.retire_custom_apps_on_sync(&[]).unwrap().is_empty());
}

#[test]
fn collect_strict_matches_submit_strict() {
    // 收录档与提交档同口径：占位 license 两档同拒，MIT 两档同放。
    for bad in ["OpenSource", "NOASSERTION", ""] {
        let mut item = draft_item("o/r", "o", "r");
        item.license = bad.to_string();
        assert!(
            validate_custom_item(&item, ValidateMode::CollectStrict, &strict_gate()).is_err(),
            "license={bad} must fail collect-strict"
        );
        assert!(validate_custom_item(&item, ValidateMode::SubmitStrict, &strict_gate()).is_err());
    }
    let mit = draft_item("o/r", "o", "r");
    assert!(validate_custom_item(&mit, ValidateMode::CollectStrict, &strict_gate()).is_ok());
    assert!(validate_custom_item(&mit, ValidateMode::SubmitStrict, &strict_gate()).is_ok());
    assert_eq!(CUSTOM_APP_STATUS_COLLECTED, "collected");
}

#[test]
fn local_release_membership_covers_selection_write_and_eviction() {
    let db = Database::open_in_memory().unwrap();
    let id = "o/r";
    db.upsert_custom_app_payload(&draft_item(id, "o", "r"))
        .unwrap();
    let snapshot = crate::local_releases::LocalRelease {
        published_at: None,
        id: id.into(),
        stars: 10,
        forks: 1,
        tag: None,
        released_at: None,
    };
    for status in ["collected", "local_collected", "submitted", "draft"] {
        db.exec_write("UPDATE custom_apps SET status=?1, archived=0", [status])
            .unwrap();
        let active = is_local_library_status(status);
        assert_eq!(
            !db.pending_local_releases("2026-11-11").unwrap().is_empty(),
            active
        );
        assert_eq!(
            db.with_immediate_transaction(|| db.save_local_releases_in_tx(
                std::slice::from_ref(&snapshot),
                "2026-11-11",
                100
            ))
            .unwrap(),
            active
        );
        if active {
            assert!(!db
                .patch_local_release_version(id, Some("old"), Some("2026-11-09"), 99, (0, 0))
                .unwrap());
            assert!(db
                .patch_local_release_version(id, Some("v2"), Some("2026-11-10"), 101, (0, 0))
                .unwrap());
            let current = db.local_release_snapshot(id).unwrap().unwrap();
            assert_eq!(current.tag.as_deref(), Some("v2"));
            assert_eq!(current.day, "2026-11-11");
            assert_eq!((current.stars, current.forks), (10, 1));
            assert_eq!(db.pending_local_releases("2026-11-12").unwrap(), [id]);
            db.exec_write("UPDATE custom_apps SET status='submitted'", [])
                .unwrap();
            assert!(db.pending_local_releases("2026-11-11").unwrap().is_empty());
        }
        db.exec_write("UPDATE custom_apps SET archived=1", [])
            .unwrap();
        assert!(db.pending_local_releases("2026-11-12").unwrap().is_empty());
        assert!(!db
            .record_exists("SELECT 1 FROM local_release_cache", [])
            .unwrap());
    }
}

#[test]
fn local_release_is_projected_only_from_observed_data_and_cleared_on_exit() {
    let db = Database::open_in_memory().unwrap();
    let mut item = draft_item("o/r", "o", "r");
    item.released_at = Some("2026-12-21".into());
    let saved = db.upsert_custom_app_payload(&item).unwrap();
    assert_eq!(saved.item.released_at, None);
    assert!(db.pending_local_releases("2026-12-21").unwrap().is_empty());
    db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(db.list_local_library_items().unwrap()[0].released_at, None);
    let url = yezi_model::github_meta::github_latest_release_endpoint("o", "r");
    db.save_etag(
        &url,
        "e",
        r#"{"tag_name":"v2","published_at":"2026-12-21T02:00:00+08:00"}"#,
        11,
    )
    .unwrap();
    let projected = db.list_local_library_items().unwrap().remove(0);
    assert_eq!(projected.default_version, "v2");
    assert_eq!(projected.released_at.as_deref(), Some("2026-12-20"));
    let no_release = crate::local_releases::LocalRelease {
        published_at: None,
        id: "o/r".into(),
        stars: 42,
        forks: 2,
        tag: None,
        released_at: None,
    };
    db.with_immediate_transaction(|| db.save_local_releases_in_tx(&[no_release], "2026-12-21", 12))
        .unwrap();
    let projected = db.list_local_library_items().unwrap().remove(0);
    assert_eq!(projected.released_at, None);
    assert_eq!(projected.stars, 42);
    assert_eq!(db.get_custom_app("o/r").unwrap().unwrap().item.stars, 0);
    assert!(db.pending_local_releases("2026-12-21").unwrap().is_empty());
    db.revert_collected_to_draft("o/r").unwrap();
    db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(db.pending_local_releases("2026-12-21").unwrap(), ["o/r"]);
}

#[test]
fn mark_custom_app_collected_sets_status_and_keeps_verified_false() {
    let db = Database::open_in_memory().unwrap();
    let mut item = draft_item("o/r", "o", "r");
    item.is_verified = true;
    db.upsert_custom_app_payload(&item).unwrap();
    let collected = db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(collected.status, CUSTOM_APP_STATUS_COLLECTED);
    assert!(!collected.archived);
    assert!(!collected.item.is_verified);
    // same truth, idempotent re-collect.
    let again = db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(again.status, CUSTOM_APP_STATUS_COLLECTED);
    // 本地库列表含该 collected 行。
    assert_eq!(db.list_local_library_apps().unwrap().len(), 1);
    assert_eq!(db.list_local_library_items().unwrap().len(), 1);
    assert!(db.get_collected_custom_item("o/r").unwrap().is_some());
    // 二次暂存不洗状态。
    let resaved = db
        .upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    assert_eq!(resaved.status, CUSTOM_APP_STATUS_COLLECTED);
}

#[test]
fn mark_custom_app_collected_rejects_placeholder_and_archived() {
    let db = Database::open_in_memory().unwrap();
    let mut placeholder = draft_item("o/r", "o", "r");
    placeholder.license = "OpenSource".to_string();
    db.upsert_custom_app_payload(&placeholder).unwrap();
    assert!(db.mark_custom_app_collected("o/r").is_err());
    assert!(db.mark_custom_app_collected("o/r").is_err());
    assert!(db.get_collected_custom_item("o/r").unwrap().is_none());

    let db2 = Database::open_in_memory().unwrap();
    db2.upsert_custom_app_payload(&draft_item("o/h", "o", "h"))
        .unwrap();
    db2.retire_custom_apps_on_sync(&["o/h".to_string()])
        .unwrap();
    assert!(db2.mark_custom_app_collected("o/h").is_err());
}

#[test]
fn revert_collected_to_draft_roundtrip() {
    // 收录往返：draft → collected → draft，pr_url 清空、is_verified 保持 false。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    let collected = db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(collected.status, CUSTOM_APP_STATUS_COLLECTED);

    let reverted = db.revert_collected_to_draft("o/r").unwrap();
    assert_eq!(reverted.status, CUSTOM_APP_STATUS_DRAFT);
    assert!(!reverted.archived);
    assert!(reverted.pr_url.is_none());
    assert!(!reverted.item.is_verified);
    assert!(db.get_collected_custom_item("o/r").unwrap().is_none());

    // 退回后可再次收录（往返闭环）。
    let recollected = db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(recollected.status, CUSTOM_APP_STATUS_COLLECTED);
}

#[test]
fn revert_collected_rejects_non_collected() {
    let db = Database::open_in_memory().unwrap();
    // 不存在行拒绝。
    assert!(db.revert_collected_to_draft("o/missing").is_err());
    // 草稿态不可退回（仅已收录行可退）。
    db.upsert_custom_app_payload(&draft_item("o/d", "o", "d"))
        .unwrap();
    let err = db
        .revert_collected_to_draft("o/d")
        .expect_err("draft must not revert");
    assert!(err.to_string().contains("仅已收录行可退回草稿"));

    // 已提交行只读，不退回。
    db.upsert_custom_app_payload(&draft_item("o/s", "o", "s"))
        .unwrap();
    db.mark_custom_app_collected("o/s").unwrap();
    db.mark_custom_app_submitted("o/s", "https://github.com/x/y/pull/1")
        .unwrap();
    let err = db
        .revert_collected_to_draft("o/s")
        .expect_err("submitted must stay read-only");
    assert!(err.to_string().contains("已提交行不可退回草稿"));

    db.upsert_custom_app_payload(&draft_item("o/h", "o", "h"))
        .unwrap();
    db.mark_custom_app_collected("o/h").unwrap();
    db.retire_custom_apps_on_sync(&["o/h".to_string()]).unwrap();
    let err = db
        .revert_collected_to_draft("o/h")
        .expect_err("archived must not revert");
    assert!(err.to_string().contains("已转正归档"));
}

#[test]
fn revert_persists_draft_and_drops_from_local_library() {
    // 退回后 status=draft 持久化，且不进本地库列表/overlay。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.mark_custom_app_collected("o/r").unwrap();
    assert_eq!(db.list_local_library_apps().unwrap().len(), 1);
    assert!(is_local_library_entry(
        &db.get_custom_app("o/r").unwrap().unwrap()
    ));

    let reverted = db.revert_collected_to_draft("o/r").unwrap();
    assert_eq!(reverted.status, CUSTOM_APP_STATUS_DRAFT);
    // 落盘断言：重读状态仍为 draft，不属于收录态。
    let stored = db.get_custom_app("o/r").unwrap().unwrap();
    assert_eq!(stored.status, CUSTOM_APP_STATUS_DRAFT);
    assert!(!is_local_library_entry(&stored));
    assert!(!is_collected_status(&stored.status));
    assert!(db.get_collected_custom_item("o/r").unwrap().is_none());
    assert!(db.list_local_library_apps().unwrap().is_empty());
    assert!(db.list_local_library_items().unwrap().is_empty());
    // 未归档列表仍含该行（draft 态，可在草稿 Tab 查看），归档位不动。
    assert!(db
        .list_custom_apps(false)
        .unwrap()
        .iter()
        .any(|e| e.id == "o/r"));
}

#[test]
fn local_library_includes_submitted_and_excludes_archived() {
    // 库内成员 = collected 系 + submitted；草稿不在库，归档行退出（权威交给远端）。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/draft", "o", "draft"))
        .unwrap();
    db.upsert_custom_app_payload(&draft_item("o/collected", "o", "collected"))
        .unwrap();
    db.mark_custom_app_collected("o/collected").unwrap();
    db.upsert_custom_app_payload(&draft_item("o/sub", "o", "sub"))
        .unwrap();
    db.mark_custom_app_collected("o/sub").unwrap();
    db.mark_custom_app_submitted("o/sub", "https://github.com/x/y/pull/1")
        .unwrap();
    db.upsert_custom_app_payload(&draft_item("o/arch", "o", "arch"))
        .unwrap();
    db.mark_custom_app_collected("o/arch").unwrap();
    db.retire_custom_apps_on_sync(&["o/arch".to_string()])
        .unwrap();

    let ids: Vec<String> = db
        .list_local_library_apps()
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(ids.len(), 2, "unexpected library members: {ids:?}");
    assert!(ids.contains(&"o/collected".to_string()));
    assert!(ids.contains(&"o/sub".to_string()));
    assert!(!ids.contains(&"o/draft".to_string()));
    assert!(!ids.contains(&"o/arch".to_string()));
    assert_eq!(db.list_local_library_items().unwrap().len(), 2);

    // 单行取件同口径（详情/安装回退）。
    let sub = db
        .get_collected_custom_item("o/sub")
        .unwrap()
        .expect("submitted stays in library");
    assert_eq!(sub.status, CUSTOM_APP_STATUS_SUBMITTED);
    assert!(db.get_collected_custom_item("o/draft").unwrap().is_none());
    assert!(db.get_collected_custom_item("o/arch").unwrap().is_none());

    // 门禁仍按 collected 系：submitted 不可重收录、不可退回草稿。
    assert!(db.mark_custom_app_collected("o/sub").is_err());
    assert!(db.revert_collected_to_draft("o/sub").is_err());
}

#[test]
fn withdraw_submitted_keeps_payload_and_allows_resubmit() {
    // 撤下：submitted → collected，pr_url 清空，payload 不变，可再次提交。
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/r", "o", "r"))
        .unwrap();
    db.mark_custom_app_collected("o/r").unwrap();
    let before = db.get_custom_app("o/r").unwrap().unwrap();
    let submitted = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/1")
        .unwrap();
    assert_eq!(submitted.status, CUSTOM_APP_STATUS_SUBMITTED);

    let withdrawn = db.withdraw_submitted("o/r").unwrap();
    assert_eq!(withdrawn.status, CUSTOM_APP_STATUS_COLLECTED);
    assert!(withdrawn.pr_url.is_none());
    assert!(!withdrawn.archived);
    assert_eq!(
        serde_json::to_string(&withdrawn.item).unwrap(),
        serde_json::to_string(&before.item).unwrap(),
        "payload must stay untouched"
    );

    // 落盘断言：重读同口径（不只看返回值）。
    let stored = db.get_custom_app("o/r").unwrap().unwrap();
    assert_eq!(stored.status, CUSTOM_APP_STATUS_COLLECTED);
    assert!(stored.pr_url.is_none());

    // 回到库内待提交态：仍在本地库且可重新提交。
    assert!(db.get_collected_custom_item("o/r").unwrap().is_some());
    let resubmitted = db
        .mark_custom_app_submitted("o/r", "https://github.com/x/y/pull/2")
        .unwrap();
    assert_eq!(resubmitted.status, CUSTOM_APP_STATUS_SUBMITTED);
    assert_eq!(
        resubmitted.pr_url.as_deref(),
        Some("https://github.com/x/y/pull/2")
    );
}

#[test]
fn withdraw_submitted_rejects_archived_and_non_submitted() {
    let db = Database::open_in_memory().unwrap();
    // 不存在行拒绝。
    assert!(db.withdraw_submitted("o/missing").is_err());
    // 草稿态不可撤下。
    db.upsert_custom_app_payload(&draft_item("o/draft", "o", "draft"))
        .unwrap();
    let err = db
        .withdraw_submitted("o/draft")
        .expect_err("draft cannot withdraw");
    assert!(err.to_string().contains("仅已提交行可标记为未提交"));
    // 已收录未提交不可撤下。
    db.upsert_custom_app_payload(&draft_item("o/collected", "o", "collected"))
        .unwrap();
    db.mark_custom_app_collected("o/collected").unwrap();
    let err = db
        .withdraw_submitted("o/collected")
        .expect_err("collected cannot withdraw");
    assert!(err.to_string().contains("仅已提交行可标记为未提交"));
    db.upsert_custom_app_payload(&draft_item("o/arch", "o", "arch"))
        .unwrap();
    db.mark_custom_app_collected("o/arch").unwrap();
    db.mark_custom_app_submitted("o/arch", "https://github.com/x/y/pull/1")
        .unwrap();
    db.retire_custom_apps_on_sync(&["o/arch".to_string()])
        .unwrap();
    let err = db
        .withdraw_submitted("o/arch")
        .expect_err("archived cannot withdraw");
    assert!(err.to_string().contains("已转正归档"));
    let stored = db.get_custom_app("o/arch").unwrap().unwrap();
    assert!(stored.archived);
    assert_eq!(stored.status, CUSTOM_APP_STATUS_SUBMITTED);
}

#[test]
fn collected_helpers_accept_legacy_local_collected_literal() {
    // on-disk `local_collected` 字面与 `collected` 同义：判定/列表both match。
    assert!(is_collected_status("collected"));
    assert!(is_collected_status("local_collected"));
    assert!(!is_collected_status("draft"));
    // 库内谓词另含 submitted；Issue/退回门禁谓词仍拒绝 submitted。
    assert!(is_local_library_status("collected"));
    assert!(is_local_library_status("local_collected"));
    assert!(is_local_library_status("submitted"));
    assert!(!is_local_library_status("draft"));
    assert!(!is_collected_status("submitted"));
    let db = Database::open_in_memory().unwrap();
    db.upsert_custom_app_payload(&draft_item("o/l", "o", "l"))
        .unwrap();
    db.exec_write(
        "UPDATE custom_apps SET status = 'local_collected' WHERE id = 'o/l'",
        [],
    )
    .unwrap();
    let stored = db.get_custom_app("o/l").unwrap().unwrap();
    assert!(is_local_library_entry(&stored));
    assert!(db.get_collected_custom_item("o/l").unwrap().is_some());
    assert_eq!(db.list_local_library_apps().unwrap().len(), 1);
    // on-disk literal can also revert and persist.
    let reverted = db.revert_collected_to_draft("o/l").unwrap();
    assert_eq!(reverted.status, CUSTOM_APP_STATUS_DRAFT);
    assert!(db.list_local_library_apps().unwrap().is_empty());
}

#[test]
fn upsert_custom_app_payload_strips_added_at_from_disk_payload() {
    let db = Database::open_in_memory().unwrap();
    let mut item = draft_item("o/clean", "o", "clean");
    item.added_at = Some("2026-10-23".to_string());
    let saved = db.upsert_custom_app_payload(&item).unwrap();
    // Read-side projection still provides added_at from created_at
    assert!(saved.item.added_at.is_some());

    // But raw payload_json in SQLite must never contain added_at
    let raw: String = db
        .conn
        .query_row(
            "SELECT payload_json FROM custom_apps WHERE id = 'o/clean'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!raw.contains("added_at"));
}

#[test]
fn update_custom_app_from_detail_and_platforms_mirror_catalog_apps_rules() {
    let db = Database::open_in_memory().unwrap();
    // draft 不受详情回写影响
    let mut draft = draft_item("o/draft", "o", "draft");
    draft.stars = 1;
    draft.platforms = vec![];
    db.upsert_custom_app_payload(&draft).unwrap();

    let mut collected = draft_item("o/col", "o", "col");
    collected.stars = 10;
    collected.forks = 2;
    collected.default_version = "v1.0.0".to_string();
    collected.platforms = vec![];
    collected.license = "GPL-3.0".to_string();
    collected.homepage = Some("https://github.com/o/col".to_string());
    collected.icon = String::new();
    db.upsert_custom_app_payload(&collected).unwrap();
    db.mark_custom_app_collected("o/col").unwrap();
    let before_token = db.get_custom_app("o/col").unwrap().unwrap().version_token;
    let before_updated_at = db.get_custom_app("o/col").unwrap().unwrap().updated_at;

    let make_detail = |id: &str| yezi_model::models::AppDetail {
        release_target: None,
        release: None,
        core: yezi_model::models::AppCore {
            id: id.to_string(),
            name: "Detail Name".to_string(),
            description_en: None,
            owner: "o".to_string(),
            repo: "col".to_string(),
            icon: "https://example.com/icon.png".to_string(),
            icon_bg: String::new(),
            description: "desc".to_string(),
            stars: 555,
            forks: 44,
            license: "MIT".to_string(),
            latest_version: "v2.0.0".to_string(),
            is_verified: true,
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: Some("https://col.dev".to_string()),
            platforms: vec!["macos".to_string()],
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
        changelog: String::new(),
        readme_markdown: String::new(),
        readme_variants: None,
        releases: vec![],
        cached_at: None,
        is_stale: None,
        is_private: false,
    };

    assert!(!db
        .update_custom_app_from_detail(&make_detail("o/draft"))
        .unwrap());
    assert!(db
        .update_custom_app_from_detail(&make_detail("o/col"))
        .unwrap());

    let got = db.get_custom_app("o/col").unwrap().unwrap();
    assert_eq!(got.item.stars, 555);
    assert_eq!(got.item.forks, 44);
    assert_eq!(got.item.default_version, "v2.0.0");
    assert_eq!(got.item.platforms, vec!["macos"]);
    assert_eq!(got.item.license, "GPL-3.0");
    assert_eq!(got.item.homepage.as_deref(), Some("https://col.dev"));
    assert_eq!(got.item.icon, "https://example.com/icon.png");
    // 不扰动 updated_at，磁盘 payload 不含 added_at
    assert_eq!(got.updated_at, before_updated_at);
    let raw: String = db
        .conn
        .query_row(
            "SELECT payload_json FROM custom_apps WHERE id = 'o/col'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!raw.contains("added_at"));

    // 已有非空平台时，update_custom_app_platforms 与 update_custom_app_from_detail 均不覆盖
    assert!(!db
        .update_custom_app_platforms("o/col", &["windows".to_string()])
        .unwrap());
    let mut stale = make_detail("o/col");
    stale.core.stars = 9999;
    stale.is_stale = Some(true);
    assert!(!db.update_custom_app_from_detail(&stale).unwrap());
    assert_eq!(db.get_custom_app("o/col").unwrap().unwrap().item.stars, 555);
    assert!(db.delete_custom_app("o/col", &before_token).unwrap());

    let id = "o/submitted";
    db.upsert_custom_app_payload(&draft_item(id, "o", "submitted"))
        .unwrap();
    db.mark_custom_app_collected(id).unwrap();
    db.mark_custom_app_submitted(id, "https://github.com/o/catalog/issues/1")
        .unwrap();
    let submitted = db.get_custom_app(id).unwrap().unwrap();
    let mut detail = make_detail(id);
    detail.core.repo = "submitted".into();
    assert!(db.update_custom_app_from_detail(&detail).unwrap());
    let updated = db.get_custom_app(id).unwrap().unwrap();
    assert_eq!(updated.status, "submitted");
    assert_eq!(updated.item.stars, 555);
    assert_eq!(updated.version_token, submitted.version_token);
    assert!(db.delete_custom_app(id, &submitted.version_token).unwrap());
}

/// 草稿校验契约（parity）：与前端 `PendingView.validationParity.test.ts` 共用
/// `tests/fixtures/draft-validation-cases.json`，断言 ok 与首个阻断字段一致
/// （UI 即时镜像 ↔ 权威门禁不漂移；新增规则先加样例）。
#[derive(serde::Deserialize)]
struct ParityFixture {
    gate: ParityGate,
    cases: Vec<ParityCase>,
}

#[derive(serde::Deserialize, Clone)]
struct ParityGate {
    enabled: bool,
    allowed: Vec<String>,
}

#[derive(serde::Deserialize)]
struct ParityCase {
    name: String,
    mode: String,
    item: ParityItem,
    #[serde(default)]
    gate: Option<ParityGate>,
    expect: ParityExpect,
}

#[derive(serde::Deserialize)]
struct ParityItem {
    id: String,
    owner: String,
    repo: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    license: String,
    // 维度样例（不参与门禁）：两侧一致透传，锁定维度存在时 ok/首错序不变。
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    install_dirs: Vec<String>,
    #[serde(default)]
    search_subdirs: Vec<String>,
    #[serde(default)]
    publishers: Vec<String>,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    identifiers: std::collections::HashMap<String, Vec<String>>,
}

#[derive(serde::Deserialize)]
struct ParityExpect {
    ok: bool,
    #[serde(default)]
    field: Option<String>,
}

/// 错误消息 → 首个阻断字段桶（顺序与 `validate_custom_item` 检查顺序一致）。
fn parity_blocked_field(message: &str) -> &'static str {
    if message.starts_with("仅支持 GitHub owner/repo")
        || message.starts_with("仓库坐标")
        || message.starts_with("无法识别的应用标识")
        || message.starts_with("草稿 id")
    {
        "identity"
    } else if message.starts_with("应用名称") {
        "name"
    } else if message.starts_with("应用描述") {
        "description"
    } else if message.starts_with("功能分类") {
        "category"
    } else if message.starts_with("官方主页") {
        "homepage"
    } else if message.starts_with("开源协议") || message.starts_with("仅收录 OSI") {
        "license"
    } else {
        "unknown"
    }
}

fn parity_item(item: &ParityItem) -> CatalogItem {
    let mut base = draft_item(&item.id, &item.owner, &item.repo);
    base.name = item.name.clone();
    base.description = item.description.clone();
    base.category = item.category.clone();
    base.homepage = item.homepage.clone();
    base.license = item.license.clone();
    // 维度字段：样例缺席时保留 draft_item 基线（与两侧空草稿默认一致）。
    if !item.aliases.is_empty() {
        base.aliases = item.aliases.clone();
    }
    if !item.install_dirs.is_empty() {
        base.install_dirs = item.install_dirs.clone();
    }
    if !item.search_subdirs.is_empty() {
        base.search_subdirs = item.search_subdirs.clone();
    }
    if !item.publishers.is_empty() {
        base.publishers = item.publishers.clone();
    }
    if !item.platforms.is_empty() {
        base.platforms = item.platforms.clone();
    }
    if !item.identifiers.is_empty() {
        base.identifiers = item.identifiers.clone();
    }
    base
}

#[test]
fn draft_validation_matches_shared_parity_cases() {
    let raw = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/draft-validation-cases.json"
    ));
    let fixture: ParityFixture = serde_json::from_str(raw).expect("parity fixture parses");
    assert!(
        !fixture.cases.is_empty(),
        "parity fixture must not be empty"
    );
    for case in &fixture.cases {
        let gate_cfg = case.gate.clone().unwrap_or_else(|| fixture.gate.clone());
        let gate = LicenseGateConfig {
            enabled: gate_cfg.enabled,
            allowed: gate_cfg.allowed,
        };
        let mode = match case.mode.as_str() {
            "draft" => ValidateMode::DraftLenient,
            "submit" => ValidateMode::SubmitStrict,
            other => panic!("unknown parity mode: {other}"),
        };
        let outcome = validate_custom_item(&parity_item(&case.item), mode, &gate);
        match (outcome, case.expect.ok) {
            (Ok(_), true) => {}
            (Err(message), false) => {
                assert_eq!(
                    parity_blocked_field(&message),
                    case.expect.field.as_deref().unwrap_or(""),
                    "case '{}' unexpected error: {}",
                    case.name,
                    message
                );
            }
            (Ok(_), false) => panic!("case '{}' expected failure but passed", case.name),
            (Err(message), true) => {
                panic!("case '{}' expected ok, got: {}", case.name, message)
            }
        }
    }
}
