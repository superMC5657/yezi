use yezi_core::runtime::CoreRuntime;

pub const ID: &str = "localsend/localsend";

/// The scanner deliberately ignores the system temp folder. Keep both search
/// roots under a private test directory alongside the crate instead.
pub fn portable_app(core: &CoreRuntime) -> tempfile::TempDir {
    let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let portable = root.path().join("portable");
    let shared = root.path().join("shared");
    let app = portable.join("localsend-localsend");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(app.join("LocalSend.exe"), b"fixture").unwrap();
    let db = core.state.db().unwrap();
    db.set_setting("portable_dir", portable.to_str().unwrap())
        .unwrap();
    db.set_setting("shared_dir", shared.to_str().unwrap())
        .unwrap();
    root
}
