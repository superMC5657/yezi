fn main() {
    #[cfg(target_os = "windows")]
    windows::embed_resources();
}

#[cfg(target_os = "windows")]
mod windows {
    use std::path::Path;

    pub fn embed_resources() {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
            return;
        }

        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let icon_path = Path::new(&manifest_dir)
            .join("..")
            .join("..")
            .join("packaging")
            .join("icons")
            .join("icon.ico");
        println!("cargo:rerun-if-changed={}", icon_path.display());

        let mut res = winresource::WindowsResource::new();
        if let Some(icon_str) = icon_path.to_str() {
            res.set_icon(icon_str);
        }
        res.set("ProductName", "YeZi");
        res.set("FileDescription", "YeZi");
        res.set("OriginalFilename", "yezi.exe");
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        if let Err(err) = res.compile() {
            panic!("failed to compile Windows resources: {err}");
        }
    }
}
