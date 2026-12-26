//! Windows WebView2 host for scripts/test-windows-readme.py.
#![cfg(target_os = "windows")]

use base64::Engine as _;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    std::env::var_os("YEZI_README_FIXTURE").unwrap().into()
}

#[tauri::command]
fn smoke_markdown() -> String {
    std::fs::read_to_string(fixture().join("README.md")).unwrap()
}

#[tauri::command]
fn fetch_or_cache_asset_url(url: String) -> Result<String, String> {
    let id = url
        .strip_prefix("https://fixture.invalid/")
        .and_then(|s| s.strip_suffix(".png"))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("unknown fixture")?;
    let bytes = std::fs::read(fixture().join(format!("{id}.png"))).map_err(|e| e.to_string())?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[tauri::command]
fn finish_smoke(app: tauri::AppHandle) {
    app.exit(0);
}

#[test]
#[ignore = "requires Windows WebView2, fixture server and clipboard isolation"]
fn native_readme() {
    let port: u16 = std::env::var("YEZI_FIXTURE_PORT").unwrap().parse().unwrap();
    let mut context = tauri::generate_context!();
    context.config_mut().build.dev_url = Some(format!("http://127.0.0.1:{port}/").parse().unwrap());
    let app = tauri::Builder::default()
        .any_thread()
        .invoke_handler(tauri::generate_handler![
            yezi_lib::commands::prepare_readme,
            smoke_markdown,
            fetch_or_cache_asset_url,
            finish_smoke
        ])
        .setup(|app| {
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("tests/narrow-detail/?native".into()),
            )
            .data_directory(fixture().join("profile"))
            .title("YeZi README smoke")
            .inner_size(1280., 860.)
            .position(-10000., 0.)
            .focused(false)
            .build()?;
            Ok(())
        })
        .build(context)
        .unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
}
