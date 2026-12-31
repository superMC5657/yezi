fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let manifest = tauri_build::AppManifest::new().commands(&[
            "get_startup_snapshot",
            "refresh_catalog",
            "device_info",
            "browse_home",
            "browse_apps",
            "favorite_apps",
            "toggle_favorite",
            "browse_detail",
            "catalog_icon",
            "apk_downloads",
            "start_apk_download",
            "cancel_apk_download",
            "apk_installs",
            "install_apk",
            "install_permission",
            "install_settings",
            "preview_apk_install",
            "preview_apk_link",
            "manage_apk",
            "check_apk_updates",
        ]);
        tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
            .expect("Android Tauri configuration");
    }
}
