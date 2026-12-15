fn main() {
    println!("cargo:rerun-if-env-changed=YEZI_GPUI_CHANNEL");
    let channel = resolve_gpui_channel();
    println!("cargo:rustc-env=YEZI_GPUI_RESOLVED_CHANNEL={channel}");
    let variant = if channel == "preview" { "preview/" } else { "" };
    println!("cargo:rustc-env=YEZI_BRAND_VARIANT={variant}");
    configure_windows_stack();
    #[cfg(target_os = "windows")]
    windows::embed_resources(channel, variant);
    #[cfg(not(target_os = "windows"))]
    let _ = channel;
}

/// Resolves `YEZI_GPUI_CHANNEL` to `"preview"` / `"stable"` (default `preview`).
///
/// Thin shells may only depend on `yezi-core` (ADR-0037), and pulling it in as a build-dependency
/// would compile the whole backend for the host, so this mirrors `ReleaseChannel::parse` with
/// literals. `main.rs` converts the result back through `ReleaseChannel::parse`, and xtask
/// `verify_binary_channel` rejects binaries whose embedded marker disagrees with `--channel`.
fn resolve_gpui_channel() -> &'static str {
    match std::env::var("YEZI_GPUI_CHANNEL") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("preview") {
                "preview"
            } else if trimmed.eq_ignore_ascii_case("stable") {
                "stable"
            } else {
                panic!("invalid YEZI_GPUI_CHANNEL={raw:?}; expected \"preview\" or \"stable\"");
            }
        }
        Err(_) => "preview",
    }
}

/// Align Windows main-thread stack reserve (default 1 MiB) with macOS/Linux (8 MiB) so
/// unoptimized GPUI debug render trees and modals do not hit `STATUS_STACK_OVERFLOW`.
fn configure_windows_stack() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    const STACK_RESERVE_BYTES: usize = 8 * 1024 * 1024;
    match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => {
            println!("cargo:rustc-link-arg-bin=yezi-gpui=/STACK:{STACK_RESERVE_BYTES}");
        }
        Ok("gnu") => {
            println!("cargo:rustc-link-arg-bin=yezi-gpui=-Wl,--stack,{STACK_RESERVE_BYTES}");
        }
        _ => {}
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::path::Path;

    pub fn embed_resources(channel: &str, variant: &str) {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
            return;
        }

        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let icon_path = Path::new(&manifest_dir)
            .join("..")
            .join("..")
            .join("assets/brand")
            .join("icons")
            .join(variant)
            .join("icon.ico");
        println!("cargo:rerun-if-changed={}", icon_path.display());

        let product_name = if channel == "preview" {
            "YeZi Preview"
        } else {
            "YeZi"
        };
        let mut res = winresource::WindowsResource::new();
        if let Some(icon_str) = icon_path.to_str() {
            res.set_icon(icon_str);
        }
        res.set("ProductName", product_name);
        res.set("FileDescription", product_name);
        res.set("OriginalFilename", "yezi-gpui.exe");
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        if let Err(err) = res.compile() {
            panic!("failed to compile Windows resources: {err}");
        }
    }
}
