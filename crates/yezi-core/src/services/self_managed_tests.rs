//! 共享目录里的链接：能纳管、能读版本，但 YeZi 不更新、不覆盖、不卸载它。

use crate::installer::InstallRequest;
use crate::models::{InstallMode, InstallScope};
use crate::scanner::ImportAppRequest;
use std::path::Path;

const ID: &str = "acme/demo";

/// 没有创建符号链接的权限时返回 `false`（Windows 未开启开发者模式的普通用户）。
fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    match made {
        Ok(()) => true,
        Err(e) if cfg!(windows) && e.raw_os_error() == Some(1314) => {
            eprintln!("skipped: this user may not create symbolic links");
            false
        }
        Err(e) => panic!("{e}"),
    }
}

fn request(id: &str, path: &Path) -> ImportAppRequest {
    ImportAppRequest {
        deb_entry_choice: None,
        expected_link_target: None,
        app_id: id.into(),
        app_name: "Demo".into(),
        version: String::new(),
        install_path: Some(path.to_string_lossy().into_owned()),
        uninstall_command: None,
        installed_at: Some(1_700_000_000),
        install_method: None,
        package_name: None,
    }
}

#[tokio::test]
async fn an_unresolvable_link_can_be_forgotten_without_following_it() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("loop.exe");
    if !link_file(&path, &path) {
        return;
    }
    let state = crate::AppState::test_with_dir(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::with_items(vec![]),
        temp.path().join("data"),
    );
    let app: crate::models::InstalledApp = serde_json::from_value(serde_json::json!({
        "app_id": ID, "app_name": "Demo", "version": "1", "installed_at": 1,
        "install_method": "self_managed", "install_scope": "self_managed",
        "install_path": path, "asset_name": "", "asset_sha256": ""
    }))
    .unwrap();
    state.db().unwrap().save_installed_app(&app).unwrap();
    let links = crate::services::list_unavailable_links(&state).unwrap();
    assert!(
        crate::services::forget_unavailable_link(&state, ID, &links[0].installation_id).unwrap()
    );
    assert_eq!(std::fs::read_link(&path).unwrap(), path);
    assert!(state
        .db()
        .unwrap()
        .get_managed_record(ID)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn a_hidden_link_cannot_be_replaced_by_an_import_batch() {
    let temp = tempfile::tempdir().unwrap();
    let state = std::sync::Arc::new(crate::AppState::test_with_dir(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::with_items(vec![]),
        temp.path().join("data"),
    ));
    let app: crate::models::InstalledApp = serde_json::from_value(serde_json::json!({
        "app_id": ID, "app_name": "Demo", "version": "1.0.0", "installed_at": 1,
        "install_method": "self_managed", "install_scope": "self_managed",
        "install_path": temp.path().join("gone.exe"), "asset_name": "", "asset_sha256": ""
    }))
    .unwrap();
    let instance = {
        let db = state.db().unwrap();
        db.save_installed_app(&app).unwrap();
        db.publish_inventory(&[ID.into()], &[]);
        assert!(db.get_installed_app(ID).unwrap().is_none());
        assert_eq!(db.reserved_import_ids().unwrap(), [ID]);
        db.installation(ID).unwrap()
    };
    let replacement = temp.path().join("replacement.exe");
    let other = temp.path().join("other.exe");
    std::fs::write(&replacement, b"other installation").unwrap();
    std::fs::write(&other, b"other app").unwrap();
    let batch = vec![request("acme/other", &other), request(ID, &replacement)];
    let err = super::scanner::import_matched_apps(state.clone(), batch.clone())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("取消管理"), "{err}");
    {
        let db = state.db().unwrap();
        assert_eq!(db.get_managed_records().unwrap(), vec![app]);
        assert_eq!(db.installation(ID).unwrap(), instance);
    }
    assert!(crate::services::unmanage_app(&state, ID.into()).unwrap());
    assert_eq!(
        super::scanner::import_matched_apps(state, batch)
            .await
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn a_stale_shared_program_rejects_the_batch_until_rescanned() {
    let temp = tempfile::Builder::new()
        .prefix(".test_shared_import_")
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap();
    let dir = temp.path().join("mine");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("tool.exe");
    std::fs::write(&path, b"original").unwrap();
    std::fs::write(dir.join("settings.json"), b"user").unwrap();
    let other = temp.path().join("other.exe");
    std::fs::write(&other, b"other").unwrap();
    let state = std::sync::Arc::new(crate::AppState::test_with_dir(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::with_items(vec![]),
        temp.path().join("data"),
    ));
    let set = |p: &Path| {
        crate::services::save_setting(&state, "shared_dir".into(), p.display().to_string()).unwrap()
    };
    set(&dir);
    let scanned = crate::scanner::custom_paths::scan_shared_dir(&dir)
        .pop()
        .unwrap();
    let mut shared = request(ID, &path);
    shared.install_method = Some("shared_dir".into());
    shared.install_path = scanned.install_location;
    let import = |selected| {
        super::scanner::import_matched_apps(
            state.clone(),
            vec![request("acme/other", &other), selected],
        )
    };
    // 另一实例的写入不会通知当前运行实例，必须凭请求本身识别过期来源。
    let next = temp.path().join("elsewhere");
    state
        .db()
        .unwrap()
        .set_setting("shared_dir", &next.to_string_lossy())
        .unwrap();
    let err = import(shared.clone()).await.unwrap_err();
    assert!(err.to_string().contains("重新扫描"), "{err}");
    // 旧版弹窗没有来源标记，也不得将刚切换掉的共享目录变为独占目录。
    set(&dir);
    set(&next);
    let legacy = import(request(ID, &path)).await.unwrap_err();
    assert!(legacy.to_string().contains("重新扫描"), "{legacy}");
    assert!(state
        .db()
        .unwrap()
        .get_managed_records()
        .unwrap()
        .is_empty());
    set(&dir);
    std::fs::rename(&path, dir.join("moved.exe")).unwrap();
    assert!(import(shared.clone()).await.is_err());
    if link_file(&other, &path) {
        assert!(import(shared.clone()).await.is_err());
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::rename(dir.join("moved.exe"), &path).unwrap();
    assert_eq!(import(shared).await.unwrap(), 2);
    state
        .db()
        .unwrap()
        .set_setting("shared_dir", &next.to_string_lossy())
        .unwrap();
    let db = state.db().unwrap();
    assert_eq!(
        db.get_installed_app(ID).unwrap().unwrap().install_method,
        "system_import"
    );
    assert_eq!(
        db.shared_dir_for_install(Some(ID)).unwrap().as_deref(),
        dir.to_str()
    );
    assert_eq!(std::fs::read(path).unwrap(), b"original");
    assert_eq!(std::fs::read(dir.join("settings.json")).unwrap(), b"user");
}

#[tokio::test]
async fn a_stale_link_rejects_the_entire_import_until_rescanned() {
    let temp = tempfile::Builder::new()
        .prefix(".test_link_import_")
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let link = bin.join("demo.exe");
    let plain = bin.join("plain.exe");
    std::fs::write(&plain, b"plain").unwrap();
    let db = crate::db::Database::open_in_memory().unwrap();
    db.set_setting("shared_dir", &bin.to_string_lossy())
        .unwrap();
    let state = std::sync::Arc::new(crate::AppState::test_with_dir(
        db,
        crate::github::CatalogService::with_items(vec![]),
        temp.path().join("data"),
    ));
    let old = temp.path().join("old.exe");
    let mut selected: ImportAppRequest = serde_json::from_value(serde_json::json!({
        "app_id": ID,
        "app_name": "Demo",
        "version": "1.0.0",
        "install_path": link,
        "installed_at": 1_700_000_000,
        "expectedLinkTarget": old,
    }))
    .unwrap();
    let import = |selected| {
        super::scanner::import_matched_apps(
            state.clone(),
            vec![request("acme/plain", &plain), selected],
        )
    };
    // A missing entry or a replacement file is stale even on hosts that cannot create links.
    for present in [false, true] {
        if present {
            std::fs::write(&link, b"replacement").unwrap();
        }
        let error = import(selected.clone()).await.unwrap_err();
        assert!(error.to_string().contains("重新扫描"), "{error}");
        assert!(state
            .db()
            .unwrap()
            .get_managed_records()
            .unwrap()
            .is_empty());
    }
    std::fs::remove_file(&link).unwrap();
    if !link_file(&old, &link) {
        return;
    }
    assert!(import(selected.clone()).await.is_err(), "broken link");
    std::fs::remove_file(&link).unwrap();
    let new = temp.path().join("new.exe");
    std::fs::write(&new, b"new").unwrap();
    assert!(link_file(&new, &link));
    let error = import(selected.clone()).await.unwrap_err();
    assert!(error.to_string().contains("重新扫描"), "{error}");
    assert!(state
        .db()
        .unwrap()
        .get_managed_records()
        .unwrap()
        .is_empty());
    selected.expected_link_target = crate::scanner::custom_paths::scan_shared_links(&bin)
        .pop()
        .unwrap()
        .link_target;
    assert!(selected.expected_link_target.is_some());
    assert_eq!(import(selected).await.unwrap(), 2);
    let managed = state.db().unwrap().get_managed_record(ID).unwrap().unwrap();
    assert!(managed.is_self_managed());
    assert_eq!(Path::new(&managed.install_path), link);
}

#[tokio::test]
async fn a_linked_program_is_read_and_forgotten_but_never_changed() {
    let temp = tempfile::Builder::new()
        .prefix(".test_self_managed_")
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap();
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let release = |version: &str| {
        let dir = temp.path().join("releases").join(version);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("demo.exe");
        std::fs::write(&program, version).unwrap();
        program
    };
    let link = bin.join("demo.exe");
    let old = release("1.2.0");
    if !link_file(&old, &link) {
        return;
    }
    let plain = bin.join("plain.exe");
    std::fs::write(&plain, b"plain").unwrap();

    let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
    opts.data_dir = Some(temp.path().join("data"));
    opts.background_tasks = false;
    opts.init_logger = false;
    let rt = crate::runtime::CoreRuntime::bootstrap(opts).unwrap();
    rt.state
        .db()
        .unwrap()
        .set_setting("shared_dir", &bin.to_string_lossy())
        .unwrap();

    // Only the link is self-managed; its ordinary neighbour stays updatable.
    rt.scanner()
        .import_matched_apps(vec![request(ID, &link), request("acme/plain", &plain)])
        .await
        .unwrap();
    let installed = rt.installer().get_installed_apps().await.unwrap();
    let find = |id: &str| installed.iter().find(|app| app.app_id == id).unwrap();
    assert_eq!(
        find("acme/plain").install_scope,
        Some(InstallScope::ExternalInplace)
    );
    let app = find(ID);
    assert!(app.is_self_managed());
    assert_eq!(app.version, "1.2.0");
    assert_eq!(Path::new(&app.install_path), link);
    rt.installer().unmanage_app("acme/plain").unwrap();

    // A remembered newer release is not offered, and nothing is looked up online.
    rt.state
        .db()
        .unwrap()
        .save_update_check(&crate::db::UpdateCheckRow {
            item: yezi_model::models::UpdateItem {
                release_target: None,
                app_id: ID.into(),
                app_name: "Demo".into(),
                current_version: "1.2.0".into(),
                latest_version: "9.9.9".into(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 1,
        })
        .unwrap();
    assert!(rt.updates().get_cached_updates().unwrap().is_empty());
    let report = rt.updates().check_inventory_updates(true).await.unwrap();
    assert!(report.items.is_empty());
    assert_eq!(report.unconfirmed, 0);

    for mode in [InstallMode::Update, InstallMode::Install, InstallMode::Auto] {
        let refused = rt
            .installer()
            .install_app(InstallRequest {
                app_id: ID.into(),
                mode,
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert!(refused.to_string().contains("由它自己更新"), "{refused}");
    }
    let refused = rt.installer().uninstall_app(ID).await.unwrap_err();
    assert!(refused.to_string().contains("取消管理"), "{refused}");
    let tools = rt.installer().tool_options(ID).await.unwrap();
    assert!(!tools.terminal && tools.actions.is_empty());

    // Its own updater replaces the link; the next refresh reads the new version.
    let new = release("1.3.0");
    std::fs::remove_file(&link).unwrap();
    let missing = rt.scanner().list_unavailable_links().unwrap();
    assert_eq!(missing.len(), 1);
    assert!(rt
        .installer()
        .get_installed_apps()
        .await
        .unwrap()
        .is_empty());
    let err = rt.installer().launch_app(ID).await.unwrap_err();
    assert!(err.to_string().contains("失效"), "{err}");
    let refused = rt
        .installer()
        .install_app(InstallRequest {
            app_id: ID.into(),
            mode: InstallMode::Install,
            asset_name: Some("demo.zip".into()),
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("取消管理"), "{refused}");
    std::fs::write(&link, b"regular file").unwrap();
    assert!(rt
        .installer()
        .get_installed_apps()
        .await
        .unwrap()
        .is_empty());
    std::fs::remove_file(&link).unwrap();
    let excluded = release("node_modules");
    assert!(link_file(&excluded, &link));
    assert!(rt
        .installer()
        .get_installed_apps()
        .await
        .unwrap()
        .is_empty());
    std::fs::remove_file(&link).unwrap();
    assert!(link_file(&new, &link));
    assert!(rt
        .scanner()
        .forget_unavailable_link(ID, &missing[0].installation_id)
        .is_err());
    assert!(rt.scanner().list_unavailable_links().unwrap().is_empty());
    let refreshed = rt.installer().get_installed_apps().await.unwrap();
    assert_eq!(refreshed.len(), 1);
    assert!(refreshed[0].is_self_managed());
    assert_eq!(refreshed[0].version, "1.3.0");
    assert_eq!(Path::new(&refreshed[0].install_path), link);

    assert!(rt.installer().unmanage_app(ID).unwrap());
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&old).unwrap(), b"1.2.0");
    assert_eq!(std::fs::read(&new).unwrap(), b"1.3.0");

    // Windows cannot delete the folder while the database is still open.
    assert!(rt.shutdown().await);
    drop(rt);
    temp.close().unwrap();
}
