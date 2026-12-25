use crate::{affinity::FEED_FEEDBACK_TTL_SECS, AppIconCycle, Database, FeedbackScope};
use rusqlite::params;

fn fixture_db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(dir.path().join("cache.db")).unwrap();
    (dir, db)
}

const INSERT_INSTALLED: &str = "INSERT INTO installed_apps(
    app_id,app_name,version,installed_at,install_method,install_path,asset_name,asset_sha256
) VALUES (?1,'Tool','1',2,'deb','/fixtures/tool','tool.deb','fixture-digest')";

#[test]
fn cycle_trim_uses_access_recency_without_refreshing_download_and_never_deletes_protected_rows() {
    let (dir, db) = fixture_db();
    db.exec_write(INSERT_INSTALLED, ["owner/Installed"])
        .unwrap();
    db.exec_write(
        "INSERT INTO catalog_apps(id,name,owner,repo,category,category_name)
                 VALUES ('owner/Catalog','Name','owner','catalog','tools','Tools')",
        [],
    )
    .unwrap();
    db.exec_write(
        "INSERT INTO custom_apps(id,payload_json,status,created_at,updated_at,archived) VALUES
            ('owner/Local','{}','collected',1,1,0), ('owner/Draft','{}','draft',1,1,0),
            ('owner/Archived','{}','collected',1,1,1)",
        [],
    )
    .unwrap();
    db.toggle_favorite("https://github.com/owner/Favorite", false)
        .unwrap();
    db.watch_app("owner/Watched", false).unwrap();
    db.set_starred("Owner", "Starred", true).unwrap();

    let protected = [
        "installed",
        "catalog",
        "local",
        "favorite",
        "watched",
        "starred",
        "pinned",
    ];
    for (idx, repo) in protected
        .into_iter()
        .chain(["draft", "archived", "tie-a", "tie-b", "viewed"])
        .enumerate()
    {
        let mut cycle = AppIconCycle::new(format!("owner/{repo}"), "owner", repo);
        cycle.updated_at = if repo.starts_with("tie-") {
            20
        } else {
            idx as i64 + 1
        };
        cycle.pinned = repo == "pinned";
        cycle.cache_file = format!("{repo}.png");
        db.upsert_icon_cycle(&cycle).unwrap();
    }
    db.exec_write(
        "INSERT INTO view_history(app_id,viewed_at) VALUES ('owner/Viewed',40)",
        [],
    )
    .unwrap();
    assert_eq!(db.prune_app_icon_cycles(9).unwrap(), 3);
    assert_eq!(db.prune_app_icon_cycles(9).unwrap(), 0);
    drop(db);

    let db = Database::open(dir.path().join("cache.db")).unwrap();
    for keep in protected.into_iter().chain(["tie-b", "viewed"]) {
        assert!(
            db.get_icon_cycle(&format!("owner/{keep}"))
                .unwrap()
                .is_some(),
            "{keep}"
        );
    }
    assert_eq!(
        db.get_icon_cycle("owner/viewed")
            .unwrap()
            .unwrap()
            .updated_at,
        12
    );
    for gone in ["tie-a", "draft", "archived"] {
        assert!(
            db.get_icon_cycle(&format!("owner/{gone}"))
                .unwrap()
                .is_none(),
            "{gone}"
        );
    }
    let files = db.protected_icon_cycle_files().unwrap();
    assert!(
        files.contains("installed.png")
            && files.contains("favorite.png")
            && files.contains("pinned.png")
    );
    assert!(!files.contains("catalog.png"));
    assert_eq!(db.prune_app_icon_cycles(0).unwrap(), 2);
    assert_eq!(db.prune_app_icon_cycles(0).unwrap(), 0);
    assert_eq!(db.get_favorite_entries().unwrap().len(), 1);
    assert!(db.installation("owner/Installed").is_ok());
}

#[test]
fn icon_metadata_prune_requires_inventory_and_preserves_publications_during_scan() {
    let (dir, db) = fixture_db();
    for (key, at) in [
        ("present.svg", 1),
        ("orphan.svg", 1),
        ("raced.svg", 20),
        ("later.svg", 21),
    ] {
        db.exec_write(
            "INSERT INTO icon_cache_meta VALUES (?1,'https://fixture.invalid/icon',?2)",
            params![key, at],
        )
        .unwrap();
    }
    let present = ["present.svg".into()].into_iter().collect();
    assert_eq!(
        db.prune_orphan_icon_cache_meta_before(&present, 20)
            .unwrap(),
        1
    );
    assert_eq!(
        db.prune_orphan_icon_cache_meta_before(&present, 20)
            .unwrap(),
        0
    );
    drop(db);
    let db = Database::open(dir.path().join("cache.db")).unwrap();
    for key in ["present.svg", "raced.svg", "later.svg"] {
        assert!(db.get_icon_cache_record(key).unwrap().is_some(), "{key}");
    }
    assert!(db.get_icon_cache_record("orphan.svg").unwrap().is_none());
    assert_eq!(db.prune_orphan_icon_cache_meta(&present).unwrap(), 2);
    assert_eq!(db.prune_orphan_icon_cache_meta(&present).unwrap(), 0);
}

#[test]
fn feedback_prune_matches_90_day_read_boundary_and_physically_deletes_only_expired() {
    let (dir, db) = fixture_db();
    let now = 2 * FEED_FEEDBACK_TTL_SECS;
    let cutoff = now - FEED_FEEDBACK_TTL_SECS;
    for (key, timestamp) in [
        ("old", cutoff - 1),
        ("boundary", cutoff),
        ("new", cutoff + 1),
        ("future", now + 1),
    ] {
        db.upsert_feed_feedback(key, FeedbackScope::App, timestamp)
            .unwrap();
    }
    db.upsert_feed_feedback("new", FeedbackScope::Category, cutoff)
        .unwrap();
    let active = db.get_active_feed_feedback(now).unwrap();
    assert_eq!(active.len(), 2);
    assert_eq!(
        db.prune_expired_feed_feedback(now, FEED_FEEDBACK_TTL_SECS)
            .unwrap(),
        3
    );
    assert_eq!(
        db.prune_expired_feed_feedback(now, FEED_FEEDBACK_TTL_SECS)
            .unwrap(),
        0
    );
    drop(db);
    let db = Database::open(dir.path().join("cache.db")).unwrap();
    assert_eq!(db.get_active_feed_feedback(now).unwrap(), active);
    let count: i64 = db
        .query_scalar_opt("SELECT count(*) FROM user_feed_feedback", [])
        .unwrap()
        .unwrap();
    assert_eq!(count, 2);
    assert!(db.prune_expired_feed_feedback(now, 0).is_err());
}

fn op(db: &Database, id: &str, kind: &str, status: &str, created: i64) {
    db.exec_write(
        "INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status,created)
         VALUES (?1,'owner/absent','remaining-id',1,?2,
                 CASE WHEN ?2='uninstall' THEN '[{},null,null]' ELSE '{}' END,?3,?4)",
        params![id,kind,status,created],
    ).unwrap();
}

fn history(
    db: &Database,
    id: &str,
    kind: &str,
    status: &str,
    created: i64,
    backup: Option<&str>,
    digest: Option<&str>,
) {
    let detail =
        serde_json::json!({"id":id,"status":status,"backup":backup,"digest":digest}).to_string();
    db.exec_write(
        "INSERT INTO uninstall_history VALUES (?1,?2,?3,?4)",
        params![id, kind, detail, created],
    )
    .unwrap();
}

#[test]
fn lifecycle_prune_keeps_live_recovery_and_joins_after_reopen() {
    let (dir, db) = fixture_db();
    for (id, kind, status) in [
        ("pending", "uninstall", "pending"),
        ("restoring", "uninstall", "restoring"),
        ("review", "single_upgrade", "needs_review"),
        ("committed", "single_upgrade", "committed"),
        ("publishing", "install_publication", "publishing"),
        ("unknown", "uninstall", "future_status"),
        ("deb-wait", "deb_install", "deb_wait"),
        ("deb-unattributed", "deb_install", "deb_unattributed"),
        ("with-backup", "uninstall", "removed"),
        ("windows-op", "uninstall", "removed"),
        ("windows-unknown", "uninstall", "removed"),
    ] {
        op(&db, id, kind, status, 1);
    }
    history(&db, "committed", "operation", "completed", 1, None, None);
    history(
        &db,
        "with-backup",
        "operation",
        "removed",
        1,
        Some("fixture/quarantine"),
        None,
    );
    history(
        &db,
        "windows-op",
        "operation",
        "removed",
        1,
        None,
        Some("windows-scan"),
    );
    history(
        &db,
        "windows-scan",
        "scan",
        "scan",
        1,
        None,
        Some(r#"{"operation":"windows-op"}"#),
    );
    // A forward scan reference is enough to preserve recovery even when
    // the legacy split scan record cannot decode its reverse reference.
    history(
        &db,
        "windows-unknown",
        "operation",
        "removed",
        1,
        None,
        Some("scan-corrupt"),
    );
    history(&db, "scan-corrupt", "scan", "scan", 1, None, Some("{"));
    history(
        &db,
        "windows-backup",
        "backup",
        "quarantined",
        1,
        Some("fixture/windows-backup"),
        None,
    );
    db.exec_write("INSERT INTO backup_bindings VALUES('windows-backup','windows-scan','unrelated-identity',200,'quarantined')",[]).unwrap();
    history(
        &db,
        "external",
        "external_install_check",
        "restart_required",
        1,
        None,
        None,
    );
    history(
        &db,
        "external-verify",
        "external_install_check",
        "install_needs_verification",
        1,
        None,
        None,
    );
    history(
        &db,
        "previous",
        "previous",
        "available",
        1,
        Some("fixture/previous"),
        None,
    );
    db.exec_write(
        "INSERT INTO uninstall_history VALUES('corrupt','operation','{',1)",
        [],
    )
    .unwrap();

    db.exec_write(INSERT_INSTALLED, ["owner/live"]).unwrap();
    db.exec_write("INSERT INTO receipt_bindings SELECT app_id,installation_id,generation FROM installation_instances WHERE app_id='owner/live'",[]).unwrap();
    db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status,created)
        SELECT 'live-deb',app_id,installation_id,generation,'deb_install',
               '{\"archive_observed\":true,\"asset\":\"tool.deb\",\"digest\":\"fixture-digest\",\"release\":\"v1\"}','deb_done',1
        FROM installation_instances WHERE app_id='owner/live'",[]).unwrap();

    for (id, at) in [("old", 2), ("ties-a", 3), ("ties-b", 3), ("recent", 4)] {
        op(&db, id, "uninstall", "cancelled", at);
        history(&db, id, "operation", "cancelled", at, None, None);
    }
    op(&db, "old-generation", "deb_install", "deb_superseded", 1);
    assert_eq!(db.prune_terminal_history_tables(2, 2).unwrap(), (2, 3));
    assert_eq!(db.prune_terminal_history_tables(2, 2).unwrap(), (0, 0));
    drop(db);

    let db = Database::open(dir.path().join("cache.db")).unwrap();
    for id in ["old", "ties-a", "old-generation"] {
        assert!(
            !db.record_exists("SELECT 1 FROM lifecycle_operations WHERE id=?1", [id])
                .unwrap(),
            "{id}"
        );
    }
    for id in [
        "ties-b",
        "recent",
        "pending",
        "restoring",
        "review",
        "committed",
        "publishing",
        "unknown",
        "deb-wait",
        "deb-unattributed",
        "with-backup",
        "windows-op",
        "windows-unknown",
        "live-deb",
    ] {
        assert!(
            db.record_exists("SELECT 1 FROM lifecycle_operations WHERE id=?1", [id])
                .unwrap(),
            "{id}"
        );
    }
    for (id, kind) in [
        ("committed", "operation"),
        ("with-backup", "operation"),
        ("windows-op", "operation"),
        ("windows-scan", "scan"),
        ("windows-backup", "backup"),
        ("windows-unknown", "operation"),
        ("scan-corrupt", "scan"),
        ("previous", "previous"),
        ("corrupt", "operation"),
    ] {
        assert!(db.uninstall_detail(id, kind).unwrap().is_some(), "{id}");
    }
    let app = db.get_managed_record("owner/live").unwrap().unwrap();
    assert_eq!(
        db.deployed_deb_release(&app).unwrap().as_deref(),
        Some("v1")
    );
    assert!(db
        .interrupted_operations()
        .unwrap()
        .iter()
        .any(|entry| entry.id == "committed" && entry.detail.is_some()));
    assert_eq!(
        db.pending_install_publications("owner/absent").unwrap(),
        ["publishing"]
    );
    assert_eq!(
        db.pending_external_installations()
            .unwrap()
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["external", "external-verify"]
    );
}

#[test]
fn same_second_pruning_keeps_the_rows_on_the_first_history_page() {
    let (_dir, db) = fixture_db();
    for (id, at) in [("z-older", 1), ("a-newer", 1), ("newest", 2)] {
        history(&db, id, "install", "completed", at, None, None);
    }
    let page = || {
        db.installation_history_page(0, 2)
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(page(), ["newest", "a-newer"]);
    assert_eq!(db.prune_terminal_history_tables(2, 0).unwrap(), (1, 0));
    assert_eq!(page(), ["newest", "a-newer"]);
    assert_eq!(db.prune_terminal_history_tables(2, 0).unwrap(), (0, 0));
}

#[test]
fn completed_external_history_expires_without_losing_rechecks_or_backups() {
    let (_dir, db) = fixture_db();
    let kind = "external_install_check";
    history(&db, "done", kind, "completed", 1, None, None);
    history(
        &db,
        "pending",
        kind,
        "install_needs_verification",
        2,
        None,
        None,
    );
    history(&db, "reboot", kind, "restart_required", 3, None, None);
    history(&db, "kept", kind, "completed", 4, Some("backup"), None);
    history(&db, "new", kind, "completed", 5, None, None);
    assert_eq!(db.prune_terminal_history_tables(1, 0).unwrap(), (1, 0));
    assert!(db.uninstall_detail("done", kind).unwrap().is_none());
    for id in ["new", "pending", "reboot", "kept"] {
        assert!(db.uninstall_detail(id, kind).unwrap().is_some());
    }
}

#[test]
fn finished_installs_leave_with_the_oldest_history() {
    let (_dir, db) = fixture_db();
    for (id, at) in [("oldest", 1), ("older", 2), ("newest", 3)] {
        history(&db, id, "install", "completed", at, None, None);
    }
    assert_eq!(db.prune_terminal_history_tables(1, 0).unwrap(), (2, 0));
    assert!(db.uninstall_detail("newest", "install").unwrap().is_some());
}

#[test]
fn a_second_table_failure_never_commits_first_table_history_prune() {
    let (dir, db) = fixture_db();
    op(&db, "gone", "uninstall", "cancelled", 2);
    history(&db, "gone", "operation", "cancelled", 2, None, None);
    db.exec_write(
        "CREATE TRIGGER reject_ops BEFORE DELETE ON lifecycle_operations
                   BEGIN SELECT RAISE(ABORT,'injected maintenance rollback'); END",
        [],
    )
    .unwrap();
    assert!(db.prune_terminal_history_tables(0, 0).is_err());
    drop(db);
    let db = Database::open(dir.path().join("cache.db")).unwrap();
    assert!(db.uninstall_detail("gone", "operation").unwrap().is_some());
    assert!(db
        .record_exists("SELECT 1 FROM lifecycle_operations WHERE id='gone'", [])
        .unwrap());
    db.exec_write("DROP TRIGGER reject_ops", []).unwrap();
    assert_eq!(db.prune_terminal_history_tables(0, 0).unwrap(), (1, 1));
}
