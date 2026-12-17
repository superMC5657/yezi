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
