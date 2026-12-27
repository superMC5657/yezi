use super::*;

pub(super) fn sample_app(id: &str, version: &str) -> InstalledApp {
    InstalledApp {
        app_id: id.to_string(),
        app_name: format!("{}-name", id),
        version: version.to_string(),
        version_source: VersionSource::Auto,
        installed_at: 0,
        install_method: "portable_zip".to_string(),
        install_scope: None,
        install_path: String::new(),
        asset_name: "a.zip".to_string(),
        asset_sha256: "x".to_string(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }
}

fn seed_update_row(db: &Database, id: &str, installed: &str, latest: &str, has_update: bool) {
    db.save_update_check(&yezi_db::UpdateCheckRow {
        item: yezi_model::models::UpdateItem {
            release_target: None,
            app_id: id.to_string(),
            app_name: format!("{id}-name"),
            current_version: installed.to_string(),
            latest_version: latest.to_string(),
            changelog: "notes".to_string(),
            icon: None,
            icon_bg: None,
        }
        .into(),
        build_changed: None,
        published_at: None,
        has_update,
        checked_at: 1,
    })
    .unwrap();
}

fn has_update(db: &Database, id: &str) -> Option<bool> {
    db.query_scalar_opt::<i64, _>(
        "SELECT has_update FROM update_results WHERE app_id = ?1",
        [id],
    )
    .unwrap()
    .map(|v| v != 0)
}

#[test]
fn record_installed_saves_app_and_drops_stale_update_row() {
    let db = Database::open_in_memory().unwrap();
    seed_update_row(&db, "o/a", "1.0.0", "1.1.0", true);

    record_installed(&db, &sample_app("o/a", "1.1.0")).unwrap();

    assert_eq!(
        db.get_installed_app("o/a").unwrap().unwrap().version,
        "1.1.0"
    );
    assert_eq!(has_update(&db, "o/a"), None);
}

#[test]
fn remove_managed_drops_record_and_update_row_only_on_hit() {
    let db = Database::open_in_memory().unwrap();
    record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
    seed_update_row(&db, "o/a", "1.0.0", "1.1.0", true);
    seed_update_row(&db, "o/orphan", "1.0.0", "1.1.0", true);

    assert!(remove_managed(&db, "o/a").unwrap());
    assert!(db.get_installed_app("o/a").unwrap().is_none());
    assert_eq!(has_update(&db, "o/a"), None);

    assert!(!remove_managed(&db, "o/orphan").unwrap());
    assert_eq!(has_update(&db, "o/orphan"), Some(true));
}

#[test]
fn same_release_rebuild_survives_skip_freeze_and_hidden_rule_changes() {
    let db = Database::open_in_memory().unwrap();
    let id = "o/rebuilt";
    let mut installed = sample_app(id, "1.0.0");
    installed.install_method = "deb".into();
    db.save_installed_app(&installed).unwrap();
    seed_update_row(&db, id, "1.0.0", "v1.0.0", true);
    db.exec_write(
        "UPDATE update_results SET build_changed=1 WHERE app_id=?1",
        [id],
    )
    .unwrap();
    set_app_skip_version(&db, id, Some("1.0.0")).unwrap();
    assert_eq!(has_update(&db, id), Some(false));
    set_app_skip_version(&db, id, None).unwrap();
    assert_eq!(has_update(&db, id), Some(true));
    set_app_frozen(&db, id, true).unwrap();
    assert_eq!(has_update(&db, id), Some(false));
    set_app_frozen(&db, id, false).unwrap();
    set_app_hidden(&db, id, true).unwrap();
    set_app_hidden(&db, id, false).unwrap();
    assert_eq!(has_update(&db, id), Some(true));
    db.rebase_update_result(id, "2.0.0", false).unwrap();
    assert_eq!(db.cached_build_change(id, "2.0.0", "v1.0.0").unwrap(), None);
}

#[test]
fn rule_changes_realign_cached_update_snapshot() {
    let db = Database::open_in_memory().unwrap();
    record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
    seed_update_row(&db, "o/a", "1.0.0", "v1.1.0", true);

    set_app_frozen(&db, "o/a", true).unwrap();
    assert_eq!(has_update(&db, "o/a"), Some(false));
    set_app_frozen(&db, "o/a", false).unwrap();
    assert_eq!(has_update(&db, "o/a"), Some(true));

    set_app_skip_version(&db, "o/a", Some("1.1.0")).unwrap();
    assert_eq!(has_update(&db, "o/a"), Some(false));
    set_app_skip_version(&db, "o/a", None).unwrap();
    assert_eq!(has_update(&db, "o/a"), Some(true));

    // 隐藏不影响判定（供「已隐藏」签管理跳过版本）。
    set_app_hidden(&db, "o/a", true).unwrap();
    assert_eq!(has_update(&db, "o/a"), Some(true));
    assert!(db.get_rule("o/a").unwrap().unwrap().is_hidden);
}

#[test]
fn rule_change_for_uninstalled_app_drops_orphan_snapshot() {
    let db = Database::open_in_memory().unwrap();
    seed_update_row(&db, "o/gone", "1.0.0", "1.1.0", true);

    set_app_frozen(&db, "o/gone", false).unwrap();

    assert_eq!(has_update(&db, "o/gone"), None);
}

#[test]
fn refresh_writes_persist_rows_and_rebase_corrected_versions() {
    let db = Database::open_in_memory().unwrap();
    record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
    record_installed(&db, &sample_app("o/b", "1.0.0")).unwrap();
    seed_update_row(&db, "o/a", "1.0.0", "1.2.0", true);
    let mut healed = sample_app("o/b", "1.0.0");
    healed.install_path = "C:\\healed\\b.exe".to_string();

    apply_refresh_writes(
        &db,
        &InstalledRefresh {
            #[cfg(any(windows, feature = "deb-fixture"))]
            appx_observations: Default::default(),
            #[cfg(target_os = "linux")]
            deb_proofs: Default::default(),
            #[cfg(target_os = "linux")]
            rpm_observations: Default::default(),
            #[cfg(target_os = "linux")]
            rpm_missing: Default::default(),
            uncertain: Vec::new(),
            updated: vec![sample_app("o/a", "1.2.0"), healed],
            corrected_versions: vec![("o/a".to_string(), "1.2.0".to_string())],
            ghost_app_ids: Vec::new(),
        },
    )
    .unwrap();

    assert_eq!(
        db.get_installed_app("o/a").unwrap().unwrap().version,
        "1.2.0"
    );
    assert_eq!(has_update(&db, "o/a"), Some(false));
    assert_eq!(
        db.get_installed_app("o/b").unwrap().unwrap().install_path,
        "C:\\healed\\b.exe"
    );
}

#[test]
fn hidden_records_survive_uncertain_rescans_and_cannot_be_resurrected_by_stale_writes() {
    let db = Database::open_in_memory().unwrap();
    let app = sample_app("owner/ghost", "1");
    record_installed(&db, &app).unwrap();
    db.publish_inventory(std::slice::from_ref(&app.app_id), &[]);
    db.publish_inventory(&[], std::slice::from_ref(&app.app_id));
    assert!(db.get_installed_apps().unwrap().is_empty());
    assert!(db.get_installed_app(&app.app_id).unwrap().is_none());
    assert_eq!(
        db.get_managed_records().unwrap(),
        std::slice::from_ref(&app)
    );
    db.publish_inventory(&[], &[]);
    assert_eq!(db.get_installed_apps().unwrap(), std::slice::from_ref(&app));
    let rev = db.inventory_revision();
    let expected = BTreeMap::from([(
        app.app_id.clone(),
        db.installation_revision(&app.app_id).unwrap(),
    )]);
    let old = InstalledRefresh {
        #[cfg(any(windows, feature = "deb-fixture"))]
        appx_observations: Default::default(),
        #[cfg(target_os = "linux")]
        deb_proofs: Default::default(),
        #[cfg(target_os = "linux")]
        rpm_observations: Default::default(),
        #[cfg(target_os = "linux")]
        rpm_missing: Default::default(),
        uncertain: Vec::new(),
        updated: vec![app.clone()],
        corrected_versions: vec![],
        ghost_app_ids: vec![],
    };
    remove_managed(&db, &app.app_id).unwrap();
    assert!(!commit_inventory(&db, rev, &expected, &old).unwrap());
    assert!(db.get_managed_records().unwrap().is_empty());
    record_installed(&db, &sample_app("owner/ghost", "2")).unwrap();
    assert!(!commit_inventory(&db, rev, &expected, &old).unwrap());
    assert_eq!(db.get_installed_apps().unwrap()[0].version, "2");
}

#[test]
fn blank_detection_never_overwrites_a_recorded_version() {
    assert!(!should_apply_detected_version("", "1.2.3"));
    assert!(!should_apply_detected_version("  ", "1.2.3"));
    assert!(!should_apply_detected_version("v1.2.3", "1.2.3"));
    assert!(should_apply_detected_version("1.2.4", "1.2.3"));
    assert!(should_apply_detected_version("1.2.3", ""));
}

#[test]
fn temp_installer_paths_are_recognised() {
    assert!(is_temp_installer_path(
        r"C:\Users\a\AppData\Local\Temp\x\app.exe"
    ));
    assert!(is_temp_installer_path(r"D:\dl\Foo-Setup.exe"));
    assert!(is_temp_installer_path("/home/a/pkg.deb"));
    assert!(!is_temp_installer_path(r"D:\Apps\Foo\foo.exe"));
}

#[test]
fn is_version_newer_is_false_when_either_side_is_blank() {
    assert!(!is_version_newer("", "1.2.3"));
    assert!(!is_version_newer("  ", "v26.02-v1.5.7-R2"));
    assert!(!is_version_newer("", "nightly"));
    assert!(!is_version_newer("1.2.3", ""));
    assert!(!is_version_newer("", ""));
}

#[test]
fn is_version_newer_strips_component_tag_prefixes_safely() {
    assert!(is_version_newer("0.166.0", "rust-v0.167.0"));
    assert!(!is_version_newer("0.167.0", "rust-v0.167.0"));
    assert!(is_version_newer("0.1.29", "sdk-typescript-v0.1.30"));
    assert!(!is_version_newer("1.0.0", "v26.02-v1.5.7-R2"));
}

#[test]
fn refresh_installed_apps_syncs_node_pm_package_json_and_ghosts_when_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg_dir = tmp.path().join("@openai").join("codex");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::write(
        pkg_dir.join("package.json"),
        r#"{"name":"@openai/codex","version":"0.9.5","bin":{"codex":"bin/codex.js"}}"#,
    )
    .unwrap();

    let mut app = sample_app("openai/codex", "0.9.0");
    app.install_method = "npm".to_string();
    app.install_path = pkg_dir.to_string_lossy().to_string();
    app.asset_name = "@openai/codex".to_string();

    let refreshed = refresh_installed_apps(vec![app.clone()]);
    assert!(refreshed.ghost_app_ids.is_empty());
    assert_eq!(refreshed.updated[0].version, "0.9.5");
    assert_eq!(
        refreshed.corrected_versions,
        vec![("openai/codex".to_string(), "0.9.5".to_string())]
    );
    assert_eq!(refreshed.updated.len(), 1);

    // 删除 package.json 模拟用户在终端外部卸载，刷新后记为幽灵隐藏
    std::fs::remove_file(pkg_dir.join("package.json")).unwrap();
    let ghosted = refresh_installed_apps(vec![app]);
    assert_eq!(ghosted.ghost_app_ids, vec!["openai/codex".to_string()]);
}

#[test]
fn set_installed_version_updates_editable_records_and_rebases_updates() {
    let db = Database::open_in_memory().unwrap();

    let mut app = sample_app("o/macast", "192.168.1.20");
    app.install_method = "system_import".to_string();
    app.version_source = VersionSource::Probed;
    record_installed(&db, &app).unwrap();
    seed_update_row(&db, "o/macast", "192.168.1.20", "v0.8.0", false);

    // 非法字符与无数字版本号应拒绝
    assert!(set_installed_version(&db, "o/macast", "bad version").is_err());
    assert!(set_installed_version(&db, "o/macast", "abc").is_err());

    // 设为实际较旧版本：写回 manual 且重算为有更新
    let saved = set_installed_version(&db, "o/macast", " 0.7.0 ").unwrap();
    assert_eq!(saved, "0.7.0");
    let stored = db.get_installed_app("o/macast").unwrap().unwrap();
    assert_eq!(stored.version, "0.7.0");
    assert_eq!(stored.version_source, VersionSource::Manual);
    assert_eq!(has_update(&db, "o/macast"), Some(true));

    // 设为最新同版本：重算为无更新
    set_installed_version(&db, "o/macast", "0.8.0").unwrap();
    assert_eq!(has_update(&db, "o/macast"), Some(false));

    // 清空版本：恢复版本未知并删除判定行
    let cleared = set_installed_version(&db, "o/macast", "   ").unwrap();
    assert_eq!(cleared, "");
    assert_eq!(
        db.get_installed_app("o/macast").unwrap().unwrap().version,
        ""
    );
    assert_eq!(has_update(&db, "o/macast"), None);

    // 自动识别与 NodePm 拒绝手动修改
    let auto_app = sample_app("o/auto", "1.0.0");
    record_installed(&db, &auto_app).unwrap();
    assert!(set_installed_version(&db, "o/auto", "2.0.0")
        .unwrap_err()
        .contains("自动识别"));

    let mut npm_app = sample_app("o/npm", "");
    npm_app.install_method = "npm".to_string();
    record_installed(&db, &npm_app).unwrap();
    assert!(set_installed_version(&db, "o/npm", "2.0.0")
        .unwrap_err()
        .contains("package.json"));
}

#[test]
fn reconcile_scanned_import_version_recovers_legacy_and_restores_auto() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join("Macast.exe");
    std::fs::write(&exe, b"fake").unwrap();

    let mut legacy_macast = sample_app("xfangfang/Macast", "192.168.1.20");
    legacy_macast.install_method = "system_import".to_string();
    legacy_macast.install_path = exe.to_string_lossy().to_string();
    legacy_macast.version_source = VersionSource::Auto;

    // 无静态条目且无 PE 版本资源：保留已有版本不丢失，但将 auto 归位为 manual 以开放修改
    let mut corrected = Vec::new();
    let changed =
        reconcile_scanned_import_version(&mut legacy_macast, &[], |_| None, &mut corrected);
    assert!(changed);
    assert_eq!(legacy_macast.version, "192.168.1.20");
    assert_eq!(legacy_macast.version_source, VersionSource::Manual);
    assert!(corrected.is_empty());

    // 一旦后续版本带上了 PE 版本资源或系统条目版本，同步版本并置回 auto
    let mut corrected2 = Vec::new();
    let changed2 = reconcile_scanned_import_version(
        &mut legacy_macast,
        &[],
        |_| Some("0.7.1".to_string()),
        &mut corrected2,
    );
    assert!(changed2);
    assert_eq!(legacy_macast.version, "0.7.1");
    assert_eq!(legacy_macast.version_source, VersionSource::Auto);
    assert_eq!(
        corrected2,
        vec![("xfangfang/Macast".to_string(), "0.7.1".to_string())]
    );

    // 非 PE 场景（如 macOS/Linux 系统条目）：静态条目无版本时归位 manual，有版本时保持 auto
    let unix_bin = tmp.path().join("tool");
    std::fs::write(&unix_bin, b"bin").unwrap();
    let unix_path = unix_bin.to_string_lossy().to_string();
    let mut unix_app = sample_app("o/unix-tool", "1.0.0");
    unix_app.install_method = "system_import".to_string();
    unix_app.install_path = unix_path.clone();
    unix_app.version_source = VersionSource::Auto;

    let mut unix_corrected = Vec::new();
    assert!(reconcile_scanned_import_version(
        &mut unix_app,
        &[],
        |_| None,
        &mut unix_corrected,
    ));
    assert_eq!(unix_app.version_source, VersionSource::Manual);

    let entry = yezi_scanner::ScannedRawApp {
        display_name: "unix-tool".to_string(),
        display_version: "1.1.0".to_string(),
        install_location: Some(unix_path),
        ..Default::default()
    };
    assert!(reconcile_scanned_import_version(
        &mut unix_app,
        &[entry],
        |_| None,
        &mut unix_corrected,
    ));
    assert_eq!(unix_app.version, "1.1.0");
    assert_eq!(unix_app.version_source, VersionSource::Auto);
}

#[test]
fn directory_needs_program_not_residue_or_uninstaller() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample_app("owner/rare-tool", "1");
    app.app_name = "rare-tool".into();
    app.install_path = dir.path().to_string_lossy().into_owned();
    std::fs::write(dir.path().join("unins000.exe"), b"").unwrap();
    std::fs::write(dir.path().join("preferences.json"), b"{}").unwrap();
    assert!(!installed_path_present(&app).unwrap());
    std::fs::write(dir.path().join("rare-tool.exe"), b"").unwrap();
    assert!(installed_path_present(&app).unwrap());
    std::fs::remove_file(dir.path().join("rare-tool.exe")).unwrap();
    assert!(!installed_path_present(&app).unwrap());
    assert!(dir.path().join("preferences.json").exists());
}

#[test]
fn invalid_manifest_is_not_proof_of_removal_or_a_different_package() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample_app("owner/rare-tool", "1");
    app.install_path = dir.path().to_string_lossy().into_owned();
    app.install_method = "npm".into();
    app.asset_name = "rare-tool".into();
    let file = dir.path().join("package.json");
    std::fs::write(&file, b"{").unwrap();
    assert!(installed_path_present(&app).is_err());
    assert!(refresh_installed_apps(vec![app.clone()])
        .ghost_app_ids
        .is_empty());
    std::fs::write(&file, r#"{"name":"unrelated","version":"5.6.7"}"#).unwrap();
    assert!(!installed_path_present(&app).unwrap());
    assert_eq!(
        refresh_installed_apps(vec![app]).ghost_app_ids,
        ["owner/rare-tool"]
    );
}

#[test]
fn portable_manifest_needs_the_actual_program_even_when_its_name_differs() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = sample_app("owner/widget", "1");
    app.install_path = dir.path().to_string_lossy().into_owned();
    std::fs::write(
        dir.path().join(".yezi-manifest.json"),
        r#"{"schema":1,"files":["app.exe","uninstall.exe","log.txt"]}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("uninstall.exe"), b"").unwrap();
    assert!(!installed_path_present(&app).unwrap());
    std::fs::write(dir.path().join("app.exe"), b"").unwrap();
    assert!(installed_path_present(&app).unwrap());
    std::fs::remove_file(dir.path().join("app.exe")).unwrap();
    assert!(!installed_path_present(&app).unwrap());
}

#[test]
fn inventory_rejects_a_sole_unrelated_helper_outside_temp_path_filters() {
    // 相对路径使测试即使在 /tmp 检出也能覆盖通用扫描器会采纳的单一 EXE 回退。
    let fixture = tempfile::Builder::new()
        .prefix("inventory-")
        .tempdir_in(".")
        .unwrap();
    let path = Path::new(fixture.path().file_name().unwrap());
    let mut app = sample_app("owner/widget", "1");
    app.app_name = "Widget".into();
    app.install_path = path.to_string_lossy().into_owned();
    std::fs::write(
        path.join(".yezi-manifest.json"),
        r#"{"schema":1,"files":["widget.exe"]}"#,
    )
    .unwrap();
    std::fs::write(path.join("widget.exe"), b"").unwrap();
    std::fs::write(path.join("helper.exe"), b"").unwrap();
    assert_eq!(
        program_entry(path, "Widget", &app.app_id).unwrap(),
        Some(path.join("widget.exe"))
    );
    std::fs::remove_file(path.join("widget.exe")).unwrap();
    assert!(yezi_scanner::AppScanner::find_exe_in_directory(
        path,
        &yezi_scanner::ScanConfig::from("widget")
    )
    .is_some());
    assert!(!installed_path_present(&app).unwrap());
    assert_eq!(
        refresh_installed_apps(vec![app]).ghost_app_ids,
        ["owner/widget"]
    );
    assert!(path.join("helper.exe").exists());
}

#[test]
fn missing_system_entry_cannot_heal_to_a_sole_unrelated_program() {
    let fixture = tempfile::Builder::new()
        .prefix("inventory-")
        .tempdir_in(".")
        .unwrap();
    let path = Path::new(fixture.path().file_name().unwrap()).join("Widget");
    std::fs::create_dir(&path).unwrap();
    let exe = path.join("widget.exe");
    std::fs::write(&exe, b"widget").unwrap();
    let mut app = sample_app("owner/widget", "1");
    app.app_name = "Widget".into();
    app.install_scope = Some(yezi_model::models::InstallScope::SystemInstaller);
    app.install_path = exe.to_string_lossy().into_owned();
    assert!(installed_path_present(&app).unwrap());
    std::fs::remove_file(&exe).unwrap();
    let config = yezi_scanner::ScanConfig::from("widget");
    for unrelated in ["helper.exe", "random.exe"] {
        let leftover = path.join(unrelated);
        std::fs::write(&leftover, b"user file").unwrap();
        let found = yezi_scanner::AppScanner::find_exe_in_directory(&path, &config).unwrap();
        assert_eq!(Path::new(&found), leftover);
        for method in ["system_import", "setup_exe"] {
            app.install_method = method.into();
            let scan = refresh_installed_apps_with(vec![app.clone()], |_| Some(found.clone()));
            assert_eq!(scan.ghost_app_ids, ["owner/widget"]);
            assert!(scan.updated.is_empty());
            assert!(leftover.exists());
        }
        std::fs::remove_file(&leftover).unwrap();
    }

    let candidate = path.join("widget-x64.exe");
    std::fs::write(&candidate, b"widget").unwrap();
    assert!(replacement_present(&app, &candidate).unwrap());
    let alias = path.join("Bulk-Crap-Uninstaller.exe");
    std::fs::write(&alias, b"declared").unwrap();
    assert!(!replacement_present(&app, &alias).unwrap());
    app.app_name = "BCUninstaller".into();
    app.app_id = "bcuninstaller/bulk-crap-uninstaller".into();
    assert!(replacement_present(&app, &alias).unwrap());
}

#[test]
fn installation_identity_distinguishes_reinstall_upgrade_and_rollback() {
    let db = Database::open_in_memory().unwrap();
    let app = sample_app("fixture/cli", "1");
    let id = &app.app_id;
    record_installed(&db, &app).unwrap();
    let first = db.installation(id).unwrap();
    record_upgrade(&db, &app).unwrap();
    let updated = db.installation(id).unwrap();
    assert_eq!(updated.installation_id, first.installation_id);
    assert_eq!(updated.generation, 2);
    assert!(db.advance_preview(&first).is_err());
    record_installed(&db, &app).unwrap();
    let fresh = db.installation(id).unwrap();
    assert_ne!(fresh.installation_id, first.installation_id);
    db.publish_inventory(std::slice::from_ref(id), &[]);
    let revision = db.inventory_revision();
    let rollback = db.with_immediate_transaction(|| {
        record_installed(&db, &app)?;
        Err::<(), _>(rusqlite::Error::InvalidQuery)
    });
    assert!(rollback.is_err());
    assert_eq!(db.inventory_revision(), revision);
    assert!(db.get_installed_app(id).unwrap().is_none());
    assert_eq!(db.installation(id).unwrap(), fresh);
    remove_managed(&db, id).unwrap();
    assert!(db.installation(id).is_err());
}

#[tokio::test]
async fn inventory_skips_an_active_install_while_the_program_is_missing() {
    let state = crate::installer::TestInstallerHost::new(Database::open_in_memory().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let app = InstalledApp {
        app_id: "org/active".into(),
        app_name: "active".into(),
        version: "1".into(),
        version_source: VersionSource::Auto,
        installed_at: 1,
        install_method: "portable_zip".into(),
        install_scope: Some(crate::installer::InstallScope::YeziPortable),
        install_path: dir.path().join("not-yet-present").display().to_string(),
        asset_name: String::new(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    record_installed(&state.db().unwrap(), &app).unwrap();
    let busy = state.install_locks.try_acquire(&app.app_id).unwrap();
    assert_eq!(load_installed_apps(&state).await.unwrap(), vec![app]);
    drop(busy);
    assert!(load_installed_apps(&state).await.unwrap().is_empty());
}

#[test]
fn delayed_launch_cannot_backfill_an_identical_reinstall() {
    let state = crate::installer::TestInstallerHost::new(Database::open_in_memory().unwrap());
    let app = sample_app("org/tool", "1");
    record_installed(&state.db().unwrap(), &app).unwrap();
    let revision = state
        .db()
        .unwrap()
        .installation_revision(&app.app_id)
        .unwrap();
    record_installed(&state.db().unwrap(), &app).unwrap();
    assert_ne!(
        revision,
        state
            .db()
            .unwrap()
            .installation_revision(&app.app_id)
            .unwrap()
    );
    let guard = state.install_locks.try_acquire(&app.app_id).unwrap();
    backfill_install_path(&state, &Some(app.clone()), revision, &guard, "", "old");
    assert_eq!(
        state.db().unwrap().get_installed_app(&app.app_id).unwrap(),
        Some(app)
    );
}

#[tokio::test]
async fn probe_cannot_touch_an_active_install() {
    let state = crate::installer::TestInstallerHost::new(Database::open_in_memory().unwrap());
    let app = sample_app("org/tool", "");
    record_installed(&state.db().unwrap(), &app).unwrap();
    let _lease = state.install_locks.try_acquire(&app.app_id).unwrap();
    let err = crate::installer::version_probe::probe_installed_version(&state, &app.app_id)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("使用"), "{err}");
}

#[cfg(unix)]
#[test]
fn macos_managed_open_reports_refused_launch_services_handoffs() {
    use std::os::unix::process::ExitStatusExt;
    let temp = yezi_net::test_support::private_tempdir();
    let parent = temp.path().join("用户 应用");
    std::fs::create_dir(&parent).unwrap();
    let neighbor = parent.join("user settings");
    std::fs::write(&neighbor, b"unchanged").unwrap();
    let gui = parent.join("My Editor.app");
    let cli = parent.join("my tool");
    std::fs::create_dir(&gui).unwrap();
    std::fs::write(&cli, b"ordinary fixture").unwrap();
    for (id, entry) in [("demo/gui", gui), ("demo/cli", cli)] {
        let db = Database::open(temp.path().join("launch.sqlite")).unwrap();
        let mut app = sample_app(id, "1.0.0");
        app.install_path = entry.display().to_string();
        record_installed(&db, &app).unwrap();
        let host = super::super::TestInstallerHost::new(db);
        for result in [
            Err(std::io::ErrorKind::PermissionDenied),
            Ok(1 << 8), // Launch Services already reported a known refusal.
            Ok(15),     // The dispatch helper ended by a signal after dispatching.
            Ok(0),
        ] {
            let mut called = false;
            let outcome = launch_installed_app_with(&host, id, true, |command| {
                assert!(!called);
                called = true;
                assert_eq!(command.get_program(), "/usr/bin/open");
                assert_eq!(command.get_args().collect::<Vec<_>>(), [entry.as_os_str()]);
                assert_eq!(command.get_current_dir(), Some(parent.as_path()));
                result
                    .map(std::process::ExitStatus::from_raw)
                    .map_err(std::io::Error::from)
            });
            assert!(called);
            match result {
                // A handoff ended by a signal may already have started the app.
                Ok(0 | 15) => assert!(outcome.unwrap()),
                Ok(_) => assert!(outcome
                    .unwrap_err()
                    .to_string()
                    .contains("macOS 未接受启动请求")),
                Err(_) => assert!(outcome
                    .unwrap_err()
                    .to_string()
                    .contains("无法请求 macOS 启动")),
            }
        }
        assert_eq!(
            host.db()
                .unwrap()
                .get_installed_app(id)
                .unwrap()
                .unwrap()
                .install_path,
            app.install_path
        );
        assert_eq!(std::fs::read(&neighbor).unwrap(), b"unchanged");
    }
}

#[test]
fn receiptless_files_require_the_correct_repository_even_after_a_rescan() {
    let temp = tempfile::tempdir().unwrap();
    let id = "acme-cli/motrix";
    let other = "acme/cli-motrix";
    let hashed = yezi_model::path_utils::hashed_dir_name(id);
    for name in ["acme-cli-motrix", "acme-cli-motrix-2", &hashed] {
        let dir = temp.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        let entry = dir.join("motrix.exe");
        std::fs::write(&entry, b"original").unwrap();
        let mut app = sample_app(id, "1");
        app.install_path = entry.display().to_string();
        for owner in [Some(other), None, Some(id)] {
            let manifest =
                serde_json::json!({"schema": 1, "app_id": owner, "files": ["motrix.exe"]});
            std::fs::write(
                dir.join(super::super::portable::YEZI_MANIFEST_FILE),
                manifest.to_string(),
            )
            .unwrap();
            let allowed = owner == Some(id) || (owner.is_none() && name == hashed);
            assert_eq!(
                super::super::protected::Files::listed(&app, None).is_ok(),
                allowed
            );
            assert_eq!(
                super::super::protected::Files::current(&app, None).is_ok(),
                allowed
            );
            assert_eq!(std::fs::read(&entry).unwrap(), b"original");
        }
    }
}

#[test]
fn torn_manifest_still_inventories_and_launches_the_recorded_portable_entry() {
    use super::super::{InstallScope, TestInstallerHost};
    let temp = yezi_net::test_support::private_tempdir();
    let root = temp.path().join("acme-tool");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let program = root.join("bin/tool.exe");
    std::fs::write(&program, b"original").unwrap();
    let db = Database::open_in_memory().unwrap();
    let mut app = sample_app("acme/tool", "1");
    app.install_scope = Some(InstallScope::YeziPortable);
    app.install_path = program.display().to_string();
    record_installed(&db, &app).unwrap();
    let host = TestInstallerHost::new(db);
    for torn in ["", r#"{"schema":1,"app_id":"acme/tool","files":["bin/"#] {
        std::fs::write(root.join(".yezi-manifest.json"), torn).unwrap();
        assert!(installed_path_present(&app).unwrap());
        let mut calls = 0;
        let launched = launch_installed_app_with(&host, &app.app_id, true, |cmd| {
            calls += 1;
            assert_eq!(
                cmd.get_args().map(Path::new).collect::<Vec<_>>(),
                [program.as_path()]
            );
            Ok(std::process::ExitStatus::default())
        });
        assert!(launched.unwrap());
        assert_eq!(calls, 1);
    }
}

#[test]
fn a_portable_receipt_cannot_launch_or_inventory_a_reused_directory() {
    use super::super::{InstallScope, TestInstallerHost};
    let temp = yezi_net::test_support::private_tempdir();
    let root = temp.path().join("acme-cli-motrix");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let program = root.join("bin/motrix.exe");
    std::fs::write(&program, b"other app").unwrap();
    std::fs::write(
        root.join(".yezi-manifest.json"),
        r#"{"schema":1,"app_id":"acme-cli/motrix","files":["bin/motrix.exe"]}"#,
    )
    .unwrap();
    let db = Database::open_in_memory().unwrap();
    let mut app = sample_app("acme/cli-motrix", "1");
    app.install_scope = Some(InstallScope::YeziPortable);
    app.install_path = program.display().to_string();
    record_installed(&db, &app).unwrap();
    let host = TestInstallerHost::new(db);
    let error = launch_installed_app_with(&host, &app.app_id, true, |_| panic!("wrong program"))
        .unwrap_err();
    assert!(error.to_string().contains("其他应用"), "{error}");
    assert!(installed_path_present(&app).is_err());
}

#[test]
fn unavailable_managed_entries_never_fall_through_to_name_discovery() {
    use super::super::{InstallScope, TestInstallerHost};
    let temp = yezi_net::test_support::private_tempdir();
    for (scope, hidden) in [
        (InstallScope::YeziPortable, false),
        (InstallScope::YeziPortable, true),
        (InstallScope::SelfManaged, true),
    ] {
        let id = "acme-cli/motrix-fixture";
        let db = Database::open_in_memory().unwrap();
        let mut app = sample_app(id, "1");
        app.install_scope = Some(scope);
        if scope == InstallScope::SelfManaged {
            app.install_method = scope.as_str().into();
        }
        app.install_path = temp
            .path()
            .join("acme-cli-motrix-fixture-2/motrix-fixture.exe")
            .display()
            .to_string();
        record_installed(&db, &app).unwrap();
        if hidden {
            db.publish_inventory(&[id.to_string()], &[]);
        }
        let host = TestInstallerHost::new(db);
        let error =
            launch_installed_app_with(&host, id, true, |_| panic!("wrong program")).unwrap_err();
        assert!(
            error.to_string().contains("失效"),
            "{scope:?} {hidden}: {error}"
        );
    }
}

#[test]
fn a_replaced_self_managed_link_is_neither_launched_nor_probed() {
    let temp = yezi_net::test_support::private_tempdir();
    let entry = temp.path().join("demo.exe");
    std::fs::write(&entry, b"unrelated regular file").unwrap();
    let mut app = sample_app("acme/demo", "");
    app.install_scope = Some(super::super::InstallScope::SelfManaged);
    app.install_method = "self_managed".into();
    app.install_path = entry.display().to_string();
    let db = Database::open_in_memory().unwrap();
    record_installed(&db, &app).unwrap();
    let host = super::super::TestInstallerHost::new(db);
    let result = launch_installed_app_with(&host, &app.app_id, true, |_| panic!("wrong program"));
    assert!(result.is_err());
    assert!(!installed_path_present(&app).unwrap());
    assert!(ensure_version_editable(&app, true).is_err());
    let refresh = refresh_installed_apps_with(vec![app], |_| panic!("rediscovery"));
    assert_eq!(refresh.ghost_app_ids, ["acme/demo"]);
}

#[test]
fn rpm_rollback_with_same_filename_cannot_become_a_rebuild_on_rule_change() {
    let db = Database::open_in_memory().unwrap();
    let id = "o/rollback";
    let mut app = sample_app(id, "3.0.0");
    app.install_method = "rpm".into();
    app.asset_name = "tool.rpm".into();
    app.asset_sha256 = "a".repeat(64);
    db.save_installed_app(&app).unwrap();
    seed_update_row(&db, id, "3.0.0", "v2.0.0", false);
    db.exec_write(
        "UPDATE update_results SET build_changed=0 WHERE app_id=?1",
        [id],
    )
    .unwrap();
    let raw = serde_json::json!({"tag_name":"v2.0.0","assets":[{"name":"tool.rpm","digest":format!("sha256:{}","b".repeat(64))}]});
    let known = db.rest_release(id, &raw.to_string()).unwrap().unwrap();
    db.confirm_release(id, &known, 3).unwrap();
    set_app_hidden(&db, id, true).unwrap();
    set_app_hidden(&db, id, false).unwrap();
    set_app_frozen(&db, id, true).unwrap();
    set_app_frozen(&db, id, false).unwrap();
    assert_eq!(
        db.cached_build_change(id, "3.0.0", "v2.0.0").unwrap(),
        Some(false)
    );
    assert_eq!(has_update(&db, id), Some(false));
    assert!(db.get_cached_updates().unwrap().is_empty());
}
