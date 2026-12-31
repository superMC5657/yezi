fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(yezi_desktop)");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("windows" | "macos" | "linux")
    ) {
        println!("cargo:rustc-cfg=yezi_desktop");
    }
}
