// Shared input for the two real shell command boundaries: a cached, explicit
// manual archive and a loopback listener which must never receive a download.
pub const APP: &str = "fixture/tool";
pub const ASSET: &str = "tool-linux-x64.7z";

pub fn seed(
    core: &yezi_core::runtime::CoreRuntime,
    downloads: &std::path::Path,
) -> std::net::TcpListener {
    let endpoint = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    endpoint.set_nonblocking(true).unwrap();
    let detail: yezi_core::models::AppDetail = serde_json::from_value(serde_json::json!({
        "id": APP, "name":"Tool","owner":"fixture","repo":"tool","icon":"","icon_bg":"",
        "release":{"repo":APP,"status":"available"},
        "description":"","stars":0,"forks":0,"license":"","latest_version":"1.0","category":"test",
        "category_name":"test","is_verified":false,"platforms":[],"changelog":"","readme_markdown":"",
        "cached_at":yezi_core::now_secs(),"releases":[{"name":ASSET,"os":"linux","arch":"x86_64","size_bytes":8000000,
        "kind":"other","download_url":format!("http://{}/{ASSET}",endpoint.local_addr().unwrap())}]
    })).unwrap();
    let db = core.state.db().unwrap();
    db.set_setting("download_dir", downloads.to_str().unwrap())
        .unwrap();
    db.save_app_detail(APP, &detail).unwrap();
    endpoint
}

pub fn assert_rejection(
    message: &str,
    listener: &std::net::TcpListener,
    downloads: &std::path::Path,
) {
    assert!(
        message.contains("仅下载") && message.contains("unsupported_format"),
        "{message}"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(downloads.read_dir().unwrap().count(), 0);
}

// Process exit and reboot are isolated at the persisted receipt boundary.
// No trusted matching program has appeared when either shell reopens the DB.
pub fn seed_pending(core: &yezi_core::runtime::CoreRuntime) {
    let db = core.state.db().unwrap();
    for (id, key, status, code) in [
        (
            "fixture/restart",
            "79dc09f629981d68c3186868d1433f0ec095795c9e54deec2115afa693189815",
            "restart_required",
            Some(3010),
        ),
        (
            "fixture/recheck",
            "1759620c9ad85f506b21945f7dbea0860c80a2d57e605187955823383ed56c3d",
            "install_needs_verification",
            None,
        ),
    ] {
        assert_eq!(db.installation_revision(id).unwrap(), 0);
        let key = format!("external-{key}");
        let row = serde_json::json!({
          "id":key,"app_id":id,"name":"Fixture","created":1,"target":"","status":status,"version":"2.0",
          "asset_sha256":"a".repeat(64),"revision":0,"restart_code":code,
          "asset":{"name":"fixture.msi","method":"msi","verifies_download":true,"attempt":77}
        });
        db.save_uninstall_history(&key, "external_install_check", &row.to_string())
            .unwrap();
    }
}
pub fn assert_pending(rows: &[yezi_core::services::UninstallHistory]) {
    for (id, status) in [
        ("fixture/restart", "restart_required"),
        ("fixture/recheck", "install_needs_verification"),
    ] {
        let row = rows
            .iter()
            .find(|r| r.app_id == id)
            .expect("original install receipt");
        assert_eq!(row.status, status);
        assert!(!row.can_restore && !row.can_delete && !row.can_rescan);
    }
}
